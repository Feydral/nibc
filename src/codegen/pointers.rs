use crate::ast::Type;
use crate::ast::expr::Expr;
use crate::ast::ops::{AssignOp, BinaryOp, UnaryOp};
use crate::ast::stmt::Assign;
use crate::codegen::code::Code;
use crate::codegen::expr::{alu_op, next};
use crate::codegen::isa::{AluOp, Instruction, R0, Reg};
use crate::codegen::memory::Slot;
use crate::codegen::regions::Region;
use crate::codegen::words::{Pair, pair};
use crate::codegen::{Generator, unsupported};
use crate::semantics::ty::Ty;
use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Binding {
    Byte(Slot),
    Word {
        low: Slot,
        high: Slot,
    },
    Array {
        first: Slot,
        len: u16,
        region: Region,
    },
    Pointer {
        low: Slot,
        high: Slot,
        region: Region,
    },
}

pub fn is_byte(ty: &Type) -> bool {
    matches!(ty, Type::Uint8 | Type::Bool)
}

pub fn is_byte_pointer(ty: &Type) -> bool {
    match ty {
        Type::Ptr(pointee) => match pointee.as_ref() {
            Type::Array { elem, .. } => is_byte(elem),
            pointee => is_byte(pointee),
        },
        _ => false,
    }
}

pub fn size_of(ty: &Type) -> u8 {
    if is_byte_pointer(ty) || *ty == Type::Uint16 {
        2
    } else {
        1
    }
}

impl Generator<'_> {
    pub fn unify(&mut self, left: Region, right: Region, span: Span) -> Result<(), Diagnostic> {
        if self.regions.unify(left, right) {
            Ok(())
        } else {
            Err(
                Diagnostic::new("this pointer would point into two memory pages", span)
                    .with_help("use separate pointers for addresses in different pages"),
            )
        }
    }

    pub fn pointer(
        &mut self,
        expr: &Expr,
        dst: Reg,
        with_high: bool,
    ) -> Result<Region, Diagnostic> {
        match expr {
            Expr::Int { value: 0, .. } => {
                self.load_address(0, dst, with_high, expr)?;
                Ok(self.regions.add())
            }
            Expr::Var { name, span } => {
                let Some(Binding::Pointer { low, high, region }) = self.lookup(name) else {
                    return Err(unsupported("this type", *span));
                };
                self.code.push(Code::Load { dst, slot: low });
                if with_high {
                    let dst = next(dst, expr)?;
                    self.code.push(Code::Load { dst, slot: high });
                }
                Ok(region)
            }
            Expr::Unary {
                op: UnaryOp::AddrOf,
                operand,
                ..
            } => match operand.as_ref() {
                Expr::Var { name, span } => {
                    let slot = match self.lookup(name) {
                        Some(Binding::Array { first, .. }) => first,
                        _ => self.variable(name, *span)?,
                    };
                    self.code.push(Code::Address {
                        dst,
                        slot,
                        high: false,
                    });
                    if with_high {
                        let dst = next(dst, expr)?;
                        self.code.push(Code::Address {
                            dst,
                            slot,
                            high: true,
                        });
                    }
                    Ok(self.regions.of_variable(slot))
                }
                Expr::Unary {
                    op: UnaryOp::Deref,
                    operand,
                    ..
                } => self.pointer(operand, dst, with_high),
                Expr::Index { base, index, .. } => {
                    self.element_address(base, index, dst, with_high)
                }
                _ => Err(unsupported("this address", expr.span())),
            },
            Expr::Cast { operand, ty, span } if is_byte_pointer(ty) => {
                let from = self.infer.infer(operand);
                if from.is_ptr() {
                    return self.pointer(operand, dst, with_high);
                }
                if let Some(address) = self.word_literal(operand) {
                    if address >= 1024 {
                        return Err(Diagnostic::new(
                            "this address is outside data memory",
                            *span,
                        ));
                    }
                    self.reserved.insert(address);
                    self.load_address(address, dst, with_high, expr)?;
                    return Ok(self.regions.fixed((address >> 8) as u8));
                }
                if from == Ty::Uint16 {
                    return Err(Diagnostic::new(
                        "only a constant 'uint16' can become a pointer",
                        *span,
                    )
                    .with_help("use a constant address, or index into an array"));
                }
                self.expr(operand, dst)?;
                if with_high {
                    let dst = next(dst, expr)?;
                    self.emit(Instruction::Ldi { dst, imm: 0 });
                }
                Ok(self.regions.fixed(0))
            }
            Expr::Binary { op, lhs, rhs } => {
                let Some(op) = alu_op(*op) else {
                    return Err(unsupported("this operator", expr.span()));
                };
                self.offset(op, lhs, rhs, dst, with_high)
            }
            Expr::Call {
                name,
                name_span,
                args,
                ..
            } => {
                self.call(name, *name_span, args, dst)?;
                Ok(self.return_region(self.function_id(name)))
            }
            _ => Err(unsupported("this pointer expression", expr.span())),
        }
    }

    pub fn offset(
        &mut self,
        op: AluOp,
        lhs: &Expr,
        rhs: &Expr,
        reg: Reg,
        with_high: bool,
    ) -> Result<Region, Diagnostic> {
        for operand in [lhs, rhs] {
            let ty = self.infer.infer(operand);
            if self.infer.pointed_array(ty).is_some() {
                return Err(unsupported("arithmetic on array pointers", operand.span()));
            }
        }
        self.offset_bytes(op, lhs, rhs, reg, with_high)
    }

    pub fn offset_bytes(
        &mut self,
        op: AluOp,
        lhs: &Expr,
        rhs: &Expr,
        reg: Reg,
        with_high: bool,
    ) -> Result<Region, Diagnostic> {
        let pointer_first = self.infer.infer(lhs).is_ptr();
        let number = if pointer_first { rhs } else { lhs };
        let pointer = if pointer_first { lhs } else { rhs };
        if let Some(value) = self.word_literal(number) {
            self.check_offset(op, pointer, value)?;
        }
        if let (true, Some(value)) = (pointer_first, self.word_literal(number)) {
            let region = self.pointer(lhs, reg, with_high)?;
            let value = if op == AluOp::Sub {
                value.wrapping_neg()
            } else {
                value
            };
            if with_high {
                let dst = pair(reg, lhs)?;
                self.add_constant(AluOp::Add, value, dst);
            } else if value as u8 != 0 {
                self.emit(Instruction::Adi {
                    dst: reg,
                    imm: value as u8,
                });
            }
            return Ok(region);
        }
        let wide = self.is_wide(number);
        let mut used = reg;
        let mut region = None;
        let mut parts = Vec::new();
        for (index, operand) in [lhs, rhs].into_iter().enumerate() {
            if index == 1 {
                used = next(used, operand)?;
            }
            let is_pointer = (index == 0) == pointer_first;
            let two = with_high && (is_pointer || wide);
            if is_pointer {
                region = Some(self.pointer(operand, used, with_high)?);
            } else if wide {
                self.word(operand, used)?;
            } else {
                self.expr(operand, used)?;
            }
            let low = used;
            let high = if two {
                used = next(used, operand)?;
                used
            } else {
                R0
            };
            parts.push(Pair { low, high });
        }
        let (mut a, mut b) = (parts[0], parts[1]);
        let out = if with_high {
            pair(reg, lhs)?
        } else {
            Pair { low: reg, high: R0 }
        };
        if !pointer_first {
            std::mem::swap(&mut a, &mut b);
        }
        if with_high {
            self.combine(op, a, b, out);
        } else {
            self.alu(op, out.low, a.low, b.low);
        }
        Ok(region.expect("pointer arithmetic has a pointer operand"))
    }

    fn constant_address(&self, expr: &Expr) -> Option<u16> {
        match expr {
            Expr::Cast { operand, .. } if self.infer.infer(operand).is_ptr() => {
                self.constant_address(operand)
            }
            Expr::Cast { operand, .. } => self.word_literal(operand),
            Expr::Binary { op, lhs, rhs } => {
                let (pointer, number) = if self.infer.infer(lhs).is_ptr() {
                    (lhs, rhs)
                } else {
                    (rhs, lhs)
                };
                let base = self.constant_address(pointer)?;
                let offset = self.word_literal(number)?;
                match op {
                    BinaryOp::Add => Some(base.wrapping_add(offset)),
                    BinaryOp::Sub => Some(base.wrapping_sub(offset)),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn check_offset(&self, op: AluOp, pointer: &Expr, offset: u16) -> Result<(), Diagnostic> {
        let leaves_page = match self.constant_address(pointer) {
            Some(base) => {
                let result = if op == AluOp::Sub {
                    base.wrapping_sub(offset)
                } else {
                    base.wrapping_add(offset)
                };
                result >> 8 != base >> 8
            }
            None => offset > u8::MAX as u16,
        };
        if leaves_page {
            return Err(Diagnostic::new(
                "this offset leaves the memory page of the pointer",
                pointer.span(),
            )
            .with_help("a pointer can only move within a page of 256 bytes"));
        }
        Ok(())
    }

    pub fn address_as_integer(
        &mut self,
        pointer: &Expr,
        dst: Reg,
        with_high: bool,
    ) -> Result<(), Diagnostic> {
        let region = self.pointer(pointer, dst, with_high)?;
        let first_page = self.regions.fixed(0);
        if self.regions.unify(region, first_page) {
            Ok(())
        } else {
            Err(Diagnostic::new(
                "only pointers into the first memory page can become integers",
                pointer.span(),
            ))
        }
    }

    fn load_address(
        &mut self,
        address: u16,
        dst: Reg,
        with_high: bool,
        expr: &Expr,
    ) -> Result<(), Diagnostic> {
        self.emit(Instruction::Ldi {
            dst,
            imm: address as u8,
        });
        if with_high {
            let dst = next(dst, expr)?;
            self.emit(Instruction::Ldi {
                dst,
                imm: (address >> 8) as u8,
            });
        }
        Ok(())
    }

    fn check_single_value(&self, pointer: &Expr) -> Result<(), Diagnostic> {
        let ty = self.infer.infer(pointer);
        if self.infer.pointed_array(ty).is_some() {
            return Err(unsupported("copying arrays", pointer.span()));
        }
        Ok(())
    }

    pub fn deref(&mut self, pointer: &Expr, dst: Reg) -> Result<(), Diagnostic> {
        self.check_single_value(pointer)?;
        let region = self.pointer(pointer, dst, false)?;
        self.code.push(Code::Read {
            dst,
            a: dst,
            region,
        });
        Ok(())
    }

    pub fn assign_deref(&mut self, pointer: &Expr, assign: &Assign) -> Result<(), Diagnostic> {
        self.check_single_value(pointer)?;
        let region = self.pointer(pointer, Reg(1), false)?;
        self.assign_through(region, assign)
    }

    pub fn operator(&self, assign: &Assign) -> Result<Option<AluOp>, Diagnostic> {
        Ok(match assign.op {
            AssignOp::Set => None,
            AssignOp::Add => Some(AluOp::Add),
            AssignOp::Sub => Some(AluOp::Sub),
            AssignOp::BitAnd => Some(AluOp::And),
            AssignOp::BitOr => Some(AluOp::Or),
            AssignOp::BitXor => Some(AluOp::Xor),
            _ => return Err(unsupported("this operator", assign.span)),
        })
    }

    pub fn assign_through(&mut self, region: Region, assign: &Assign) -> Result<(), Diagnostic> {
        let address = Reg(1);
        let value = Reg(2);
        match self.operator(assign)? {
            Some(op) => {
                self.code.push(Code::Read {
                    dst: value,
                    a: address,
                    region,
                });
                let other = Reg(3);
                self.expr(&assign.value, other)?;
                self.emit(Instruction::Alu {
                    op,
                    dst: value,
                    a: value,
                    b: other,
                });
            }
            None => self.expr(&assign.value, value)?,
        }
        self.code.push(Code::Write {
            src: value,
            a: address,
            region,
        });
        Ok(())
    }
}
