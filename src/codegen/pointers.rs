use crate::ast::Type;
use crate::ast::expr::Expr;
use crate::ast::ops::{AssignOp, UnaryOp};
use crate::ast::stmt::Assign;
use crate::codegen::code::Code;
use crate::codegen::expr::{constant, literal, next};
use crate::codegen::isa::{AluOp, Instruction, Reg};
use crate::codegen::memory::Slot;
use crate::codegen::regions::Region;
use crate::codegen::{Generator, unsupported};
use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Binding {
    Byte(Slot),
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
    matches!(ty, Type::Ptr(pointee) if is_byte(pointee))
}

pub fn size_of(ty: &Type) -> u8 {
    if is_byte_pointer(ty) { 2 } else { 1 }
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

    fn is_pointer(&self, expr: &Expr) -> bool {
        match expr {
            Expr::Var { name, .. } => matches!(self.lookup(name), Some(Binding::Pointer { .. })),
            Expr::Unary { op, .. } => *op == UnaryOp::AddrOf,
            Expr::Cast { ty, .. } => matches!(ty, Type::Ptr(_)),
            Expr::Call { name, .. } => {
                let id = self.function_id(name);
                matches!(self.program.functions[id].return_type, Type::Ptr(_))
            }
            _ => false,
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
                    let slot = self.variable(name, *span)?;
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
                _ => Err(unsupported("this address", expr.span())),
            },
            Expr::Cast { operand, ty, span } if is_byte_pointer(ty) => {
                if self.is_pointer(operand) {
                    return self.pointer(operand, dst, with_high);
                }
                if let Some(address) = literal(operand).or(constant(operand).map(u16::from)) {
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
                self.expr(operand, dst)?;
                if with_high {
                    let dst = next(dst, expr)?;
                    self.emit(Instruction::Ldi { dst, imm: 0 });
                }
                Ok(self.regions.fixed(0))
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

    pub fn deref(&mut self, pointer: &Expr, dst: Reg) -> Result<(), Diagnostic> {
        let region = self.pointer(pointer, dst, false)?;
        self.code.push(Code::Read {
            dst,
            a: dst,
            region,
        });
        Ok(())
    }

    pub fn assign_deref(&mut self, pointer: &Expr, assign: &Assign) -> Result<(), Diagnostic> {
        let address = Reg(1);
        let value = Reg(2);
        let region = self.pointer(pointer, address, false)?;
        let op = match assign.op {
            AssignOp::Set => None,
            AssignOp::Add => Some(AluOp::Add),
            AssignOp::Sub => Some(AluOp::Sub),
            AssignOp::BitAnd => Some(AluOp::And),
            AssignOp::BitOr => Some(AluOp::Or),
            AssignOp::BitXor => Some(AluOp::Xor),
            _ => return Err(unsupported("this operator", assign.span)),
        };
        match op {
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
