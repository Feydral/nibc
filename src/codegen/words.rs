use crate::ast::Type;
use crate::ast::expr::Expr;
use crate::ast::ops::{BinaryOp, UnaryOp};
use crate::codegen::arithmetic::is_arithmetic;
use crate::codegen::code::Code;
use crate::codegen::expr::{alu_op, constant, has_call, literal, next, registers_needed};
use crate::codegen::isa::{AluOp, Flag, Instruction, R0, Reg};
use crate::codegen::pointers::Binding;
use crate::codegen::{Generator, unsupported};
use crate::semantics::ty::Ty;
use crate::source::diagnostics::Diagnostic;

#[derive(Clone, Copy)]
pub struct Pair {
    pub low: Reg,
    pub high: Reg,
}

pub fn pair(reg: Reg, expr: &Expr) -> Result<Pair, Diagnostic> {
    Ok(Pair {
        low: reg,
        high: next(reg, expr)?,
    })
}

impl Generator<'_> {
    pub fn word_literal(&self, expr: &Expr) -> Option<u16> {
        match expr {
            Expr::Cast {
                operand,
                ty: Type::Uint16,
                ..
            } => match self.infer.infer(operand) {
                Ty::Uint8 => constant(operand).map(u16::from),
                _ => self.word_literal(operand),
            },
            Expr::Sizeof { .. } => match self.infer.infer(expr) {
                Ty::Lit(value) => value,
                _ => None,
            },
            _ => literal(expr),
        }
    }

    pub fn is_wide(&self, expr: &Expr) -> bool {
        match self.infer.infer(expr) {
            Ty::Uint16 | Ty::Ptr(_) => true,
            Ty::Lit(value) => value.is_none_or(|value| value > u8::MAX as u16),
            _ => false,
        }
    }

    pub fn is_wide_comparison(&self, lhs: &Expr, rhs: &Expr) -> bool {
        match (self.infer.infer(lhs), self.infer.infer(rhs)) {
            (Ty::Uint8 | Ty::Bool, _) | (_, Ty::Uint8 | Ty::Bool) => false,
            _ => self.is_wide(lhs) || self.is_wide(rhs),
        }
    }

    pub fn load_word(&mut self, value: u16, dst: Pair) {
        self.emit(Instruction::Ldi {
            dst: dst.low,
            imm: value as u8,
        });
        self.emit(Instruction::Ldi {
            dst: dst.high,
            imm: (value >> 8) as u8,
        });
    }

    pub fn word(&mut self, expr: &Expr, reg: Reg) -> Result<(), Diagnostic> {
        let dst = pair(reg, expr)?;
        if self.is_out_of_registers(expr, reg) {
            return self.relocate(reg, 2, |generator, reg| generator.word(expr, reg));
        }
        if let Some(value) = self.word_literal(expr) {
            self.load_word(value, dst);
            return Ok(());
        }
        if self.infer.infer(expr).is_ptr() {
            self.pointer(expr, reg, true)?;
            return Ok(());
        }
        match expr {
            Expr::Var { name, span } => {
                let Some(Binding::Word { low, high }) = self.lookup(name) else {
                    return Err(unsupported("this type", *span));
                };
                self.code.push(Code::Load {
                    dst: dst.low,
                    slot: low,
                });
                self.code.push(Code::Load {
                    dst: dst.high,
                    slot: high,
                });
            }
            Expr::Cast {
                operand,
                ty: Type::Uint16,
                ..
            } => match self.infer.infer(operand) {
                Ty::Uint8 | Ty::Bool => {
                    self.expr(operand, reg)?;
                    self.emit(Instruction::Ldi {
                        dst: dst.high,
                        imm: 0,
                    });
                }
                Ty::Ptr(_) => self.address_as_integer(operand, reg, true)?,
                _ => self.word(operand, reg)?,
            },
            Expr::Unary {
                op: UnaryOp::BitNot,
                operand,
                ..
            } => {
                self.word(operand, reg)?;
                for byte in [dst.low, dst.high] {
                    self.emit(Instruction::Not { dst: byte, a: byte });
                }
            }
            Expr::Binary { op, lhs, rhs } if is_arithmetic(*op) => {
                self.arithmetic_word(*op, lhs, rhs, reg)?;
            }
            Expr::Binary { op, lhs, rhs } => {
                let Some(op) = alu_op(*op) else {
                    return Err(unsupported("this operator", expr.span()));
                };
                self.word_binary(op, lhs, rhs, reg)?;
            }
            Expr::Field { .. }
            | Expr::Index { .. }
            | Expr::Unary {
                op: UnaryOp::Deref, ..
            } => self.load_word_place(expr, dst)?,
            Expr::Call { .. } | Expr::MethodCall { .. } | Expr::StaticCall { .. } => {
                self.call(expr, reg)?;
            }
            _ => return Err(unsupported("this expression", expr.span())),
        }
        Ok(())
    }

    pub fn word_binary(
        &mut self,
        op: AluOp,
        lhs: &Expr,
        rhs: &Expr,
        reg: Reg,
    ) -> Result<(), Diagnostic> {
        let dst = pair(reg, lhs)?;
        if let (AluOp::Add | AluOp::Sub, Some(value)) = (op, self.word_literal(rhs)) {
            self.word(lhs, reg)?;
            self.add_constant(op, value, dst);
            return Ok(());
        }
        let swapped =
            !has_call(lhs) && !has_call(rhs) && registers_needed(rhs) > registers_needed(lhs);
        let (first, second) = if swapped { (rhs, lhs) } else { (lhs, rhs) };
        self.word(first, reg)?;
        let above = next(dst.high, second)?;
        self.word(second, above)?;
        let other = pair(above, second)?;
        let (a, b) = if swapped { (other, dst) } else { (dst, other) };
        self.combine(op, a, b, dst);
        Ok(())
    }

    pub fn combine(&mut self, op: AluOp, a: Pair, b: Pair, out: Pair) {
        self.emit(Instruction::Alu {
            op,
            dst: out.low,
            a: a.low,
            b: b.low,
        });
        match op {
            AluOp::Add => self.adjust_if_carry(true, a.high, 1),
            AluOp::Sub => self.adjust_if_carry(false, a.high, 255),
            AluOp::And | AluOp::Or | AluOp::Xor => {}
        }
        self.emit(Instruction::Alu {
            op,
            dst: out.high,
            a: a.high,
            b: b.high,
        });
    }

    fn adjust_if_carry(&mut self, set: bool, reg: Reg, imm: u8) {
        let done = self.new_label();
        if set {
            let carry = self.new_label();
            self.code.push(Code::Branch(Flag::Carry, carry));
            self.jump(done);
            self.place(carry);
        } else {
            self.code.push(Code::Branch(Flag::Carry, done));
        }
        self.emit(Instruction::Adi { dst: reg, imm });
        self.place(done);
    }

    pub fn add_constant(&mut self, op: AluOp, value: u16, dst: Pair) {
        let value = if op == AluOp::Sub {
            value.wrapping_neg()
        } else {
            value
        };
        let (low, high) = (value as u8, (value >> 8) as u8);
        if low != 0 {
            self.emit(Instruction::Adi {
                dst: dst.low,
                imm: low,
            });
            self.adjust_if_carry(true, dst.high, 1);
        }
        if high != 0 {
            self.emit(Instruction::Adi {
                dst: dst.high,
                imm: high,
            });
        }
    }

    pub fn compare_words(
        &mut self,
        op: BinaryOp,
        lhs: &Expr,
        rhs: &Expr,
        reg: Reg,
    ) -> Result<(), Diagnostic> {
        let left = pair(reg, lhs)?;
        self.word(lhs, reg)?;
        let above = next(left.high, rhs)?;
        self.word(rhs, above)?;
        let right = pair(above, rhs)?;
        match op {
            BinaryOp::Eq | BinaryOp::Ne => {
                self.alu(AluOp::Xor, left.low, left.low, right.low);
                self.alu(AluOp::Xor, left.high, left.high, right.high);
                self.alu(AluOp::Or, R0, left.low, left.high);
            }
            _ => {
                let (a, b) = if matches!(op, BinaryOp::Gt | BinaryOp::Le) {
                    (right, left)
                } else {
                    (left, right)
                };
                let same = self.new_label();
                let done = self.new_label();
                self.alu(AluOp::Sub, R0, a.high, b.high);
                self.code.push(Code::Branch(Flag::Zero, same));
                self.jump(done);
                self.place(same);
                self.alu(AluOp::Sub, R0, a.low, b.low);
                self.place(done);
            }
        }
        Ok(())
    }

    pub fn alu(&mut self, op: AluOp, dst: Reg, a: Reg, b: Reg) {
        self.emit(Instruction::Alu { op, dst, a, b });
    }
}
