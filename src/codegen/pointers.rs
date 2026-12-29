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
    },
    Struct {
        first: Slot,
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

pub fn is_pointer_type(ty: &Type) -> bool {
    matches!(ty, Type::Ptr(_))
}

pub fn size_of(ty: &Type) -> u8 {
    if is_pointer_type(ty) || *ty == Type::Uint16 {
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
        if self.is_out_of_registers(expr, dst) {
            let bytes = if with_high {
                next(dst, expr)?;
                2
            } else {
                1
            };
            return self.relocate(dst, bytes, |generator, reg| {
                generator.pointer(expr, reg, with_high)
            });
        }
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
                span,
            } => match operand.as_ref() {
                Expr::Unary {
                    op: UnaryOp::Deref,
                    operand,
                    ..
                } => self.pointer(operand, dst, with_high),
                place => {
                    if let Expr::Var { name, .. } = place
                        && let Some(Binding::Pointer { region, .. }) = self.lookup(name)
                    {
                        let ty = self.infer.infer(place);
                        let stored = self.stored_region(ty);
                        self.unify(region, stored, *span)?;
                    }
                    self.place_address(place, dst, with_high, *span)
                }
            },
            Expr::Field { .. }
            | Expr::Index { .. }
            | Expr::Unary {
                op: UnaryOp::Deref, ..
            } => {
                if with_high {
                    let pair = pair(dst, expr)?;
                    self.load_word_place(expr, pair)?;
                } else {
                    let place = self.locate_place(expr, dst)?;
                    let place = self.reach(place, 1);
                    self.load_byte(place, dst);
                }
                Ok(self.stored_region(self.infer.infer(expr)))
            }
            Expr::Cast { operand, ty, span } if is_pointer_type(ty) => {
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
            Expr::Call { .. } | Expr::MethodCall { .. } | Expr::StaticCall { .. } => {
                let id = self.call(expr, dst)?;
                Ok(self.return_region(id))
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
        let pointer_first = self.infer.infer(lhs).is_ptr();
        let number = if pointer_first { rhs } else { lhs };
        let pointer = if pointer_first { lhs } else { rhs };
        let size = self.element_size(pointer);
        let constant = self
            .word_literal(number)
            .map(|value| value.wrapping_mul(size));
        if let Some(value) = constant {
            self.check_offset(op, pointer, value)?;
        }
        if let (true, Some(value)) = (pointer_first, constant) {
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
        let wide = size == 1 && self.is_wide(number);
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
            } else {
                if self.is_wide(operand) {
                    self.word(operand, used)?;
                } else {
                    self.expr(operand, used)?;
                }
                if size != 1 {
                    self.scale(used, size as u8, operand)?;
                }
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

    fn element_size(&self, pointer: &Expr) -> u16 {
        let ty = self.infer.infer(pointer);
        self.infer.pointed_size(ty).unwrap_or(1)
    }

    pub fn advance_pointer(
        &mut self,
        op: AluOp,
        pointer: &Expr,
        number: &Expr,
        value: Pair,
        reg: Reg,
    ) -> Result<(), Diagnostic> {
        let size = self.element_size(pointer);
        if let Some(constant) = self.word_literal(number) {
            let offset = constant.wrapping_mul(size);
            self.check_offset(op, pointer, offset)?;
            self.add_constant(op, offset, value);
            return Ok(());
        }
        let wide = self.is_wide(number);
        if wide {
            self.word(number, reg)?;
        } else {
            self.expr(number, reg)?;
        }
        let high = if wide && size == 1 {
            next(reg, number)?
        } else {
            R0
        };
        if size != 1 {
            self.scale(reg, size as u8, number)?;
        }
        self.combine(op, value, Pair { low: reg, high }, value);
        Ok(())
    }

    pub fn stored_region(&mut self, ty: Ty) -> Region {
        if let Some((_, region)) = self.stored_regions.iter().find(|(stored, _)| *stored == ty) {
            return *region;
        }
        let region = self.regions.add();
        self.stored_regions.push((ty, region));
        region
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
                let offset = self
                    .word_literal(number)?
                    .wrapping_mul(self.element_size(pointer));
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
}
