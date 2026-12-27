use crate::ast::Type;
use crate::ast::expr::Expr;
use crate::ast::ops::{BinaryOp, UnaryOp};
use crate::codegen::code::Code;
use crate::codegen::isa::{AluOp, Instruction, R0, Reg};
use crate::codegen::{Generator, unsupported};
use crate::semantics::ty::Ty;
use crate::source::diagnostics::Diagnostic;

const LAST_REGISTER: u8 = 7;

pub fn constant(expr: &Expr) -> Option<u8> {
    match expr {
        Expr::Int { value, .. } => Some(*value as u8),
        Expr::Bool { value, .. } => Some(*value as u8),
        Expr::Cast {
            operand,
            ty: Type::Uint8,
            ..
        } => constant(operand),
        Expr::Unary { op, operand, .. } => match op {
            UnaryOp::Not => Some(constant(operand)? ^ 1),
            UnaryOp::BitNot => Some(!constant(operand)?),
            UnaryOp::AddrOf | UnaryOp::Deref => None,
        },
        Expr::Binary { op, lhs, rhs } => {
            let (lhs, rhs) = (constant(lhs)?, constant(rhs)?);
            match op {
                BinaryOp::Add => Some(lhs.wrapping_add(rhs)),
                BinaryOp::Sub => Some(lhs.wrapping_sub(rhs)),
                BinaryOp::BitAnd => Some(lhs & rhs),
                BinaryOp::BitOr => Some(lhs | rhs),
                BinaryOp::BitXor => Some(lhs ^ rhs),
                _ => None,
            }
        }
        _ => None,
    }
}

pub fn alu_op(op: BinaryOp) -> Option<AluOp> {
    match op {
        BinaryOp::Add => Some(AluOp::Add),
        BinaryOp::Sub => Some(AluOp::Sub),
        BinaryOp::BitAnd => Some(AluOp::And),
        BinaryOp::BitOr => Some(AluOp::Or),
        BinaryOp::BitXor => Some(AluOp::Xor),
        _ => None,
    }
}

pub fn literal(expr: &Expr) -> Option<u16> {
    match expr {
        Expr::Int { value, .. } => Some(*value),
        Expr::Unary {
            op: UnaryOp::BitNot,
            operand,
            ..
        } => Some(!literal(operand)?),
        Expr::Binary { op, lhs, rhs } => {
            let (lhs, rhs) = (literal(lhs)?, literal(rhs)?);
            match op {
                BinaryOp::Add => Some(lhs.wrapping_add(rhs)),
                BinaryOp::Sub => Some(lhs.wrapping_sub(rhs)),
                BinaryOp::BitAnd => Some(lhs & rhs),
                BinaryOp::BitOr => Some(lhs | rhs),
                BinaryOp::BitXor => Some(lhs ^ rhs),
                _ => None,
            }
        }
        _ => None,
    }
}

fn immediate(op: AluOp, value: u8) -> Option<u8> {
    match op {
        AluOp::Add => Some(value),
        AluOp::Sub => Some(value.wrapping_neg()),
        AluOp::And | AluOp::Or | AluOp::Xor => None,
    }
}

pub fn has_call(expr: &Expr) -> bool {
    match expr {
        Expr::Call { .. } => true,
        Expr::Index { base, index, .. } => has_call(base) || has_call(index),
        Expr::Field { base, .. } => has_call(base),
        Expr::Cast { operand, .. } | Expr::Unary { operand, .. } => has_call(operand),
        Expr::Binary { lhs, rhs, .. } => has_call(lhs) || has_call(rhs),
        _ => false,
    }
}

pub fn registers_needed(expr: &Expr) -> u8 {
    if constant(expr).is_some() {
        return 1;
    }
    match expr {
        Expr::Cast { operand, .. } => registers_needed(operand),
        Expr::Unary {
            op: UnaryOp::Not,
            operand,
            ..
        } => registers_needed(operand).max(2),
        Expr::Unary {
            op: UnaryOp::Deref,
            operand,
            ..
        } => registers_needed(operand).max(2),
        Expr::Unary { operand, .. } => registers_needed(operand),
        Expr::Binary { lhs, rhs, .. } => {
            let (lhs, rhs) = (registers_needed(lhs), registers_needed(rhs));
            if lhs == rhs {
                lhs.saturating_add(1)
            } else {
                lhs.max(rhs)
            }
        }
        Expr::Index { base, index, .. } => registers_needed(base)
            .max(registers_needed(index).saturating_add(1))
            .max(2),
        Expr::Field { base, .. } => registers_needed(base),
        _ => 1,
    }
}

pub fn next(reg: Reg, expr: &Expr) -> Result<Reg, Diagnostic> {
    if reg.0 < LAST_REGISTER {
        Ok(Reg(reg.0 + 1))
    } else {
        Err(Diagnostic::new("expression is too complex", expr.span())
            .with_help("split it into several variables"))
    }
}

impl Generator<'_> {
    pub fn expr(&mut self, expr: &Expr, dst: Reg) -> Result<(), Diagnostic> {
        if let Some(imm) = constant(expr) {
            self.emit(Instruction::Ldi { dst, imm });
            return Ok(());
        }
        match expr {
            Expr::Var { name, span } => {
                let slot = self.variable(name, *span)?;
                self.code.push(Code::Load { dst, slot });
            }
            Expr::Cast {
                operand,
                ty: Type::Uint8,
                ..
            } => match self.infer.infer(operand) {
                Ty::Uint16 => self.word(operand, dst)?,
                Ty::Ptr(_) => self.address_as_integer(operand, dst, false)?,
                _ => self.expr(operand, dst)?,
            },
            Expr::Index { .. } | Expr::Field { .. } => self.load_place(expr, dst)?,
            Expr::Sizeof { .. } => {
                let imm = self.word_literal(expr).unwrap_or_default() as u8;
                self.emit(Instruction::Ldi { dst, imm });
            }
            Expr::Call {
                name,
                name_span,
                args,
                ..
            } => self.call(name, *name_span, args, dst)?,
            Expr::Unary {
                op: UnaryOp::Deref, ..
            } => self.load_place(expr, dst)?,
            Expr::Unary {
                op: UnaryOp::BitNot,
                operand,
                ..
            } => {
                self.expr(operand, dst)?;
                self.emit(Instruction::Not { dst, a: dst });
            }
            Expr::Unary {
                op: UnaryOp::Not,
                operand,
                ..
            } => {
                self.expr(operand, dst)?;
                let one = next(dst, expr)?;
                self.emit(Instruction::Ldi { dst: one, imm: 1 });
                self.emit(Instruction::Alu {
                    op: AluOp::Xor,
                    dst,
                    a: dst,
                    b: one,
                });
            }
            Expr::Binary { op, lhs, rhs } => match op {
                BinaryOp::Eq
                | BinaryOp::Ne
                | BinaryOp::Lt
                | BinaryOp::Le
                | BinaryOp::Gt
                | BinaryOp::Ge
                | BinaryOp::And
                | BinaryOp::Or => self.materialize(expr, dst)?,
                _ => {
                    let Some(op) = alu_op(*op) else {
                        return Err(unsupported("this operator", expr.span()));
                    };
                    self.binary(op, lhs, rhs, dst, dst)?;
                }
            },
            _ => return Err(unsupported("this expression", expr.span())),
        }
        Ok(())
    }

    pub fn binary(
        &mut self,
        op: AluOp,
        lhs: &Expr,
        rhs: &Expr,
        reg: Reg,
        out: Reg,
    ) -> Result<(), Diagnostic> {
        let folded = constant(rhs).and_then(|value| immediate(op, value));
        if let (Some(imm), true) = (folded, out == reg) {
            self.expr(lhs, reg)?;
            if imm != 0 {
                self.emit(Instruction::Adi { dst: reg, imm });
            }
            return Ok(());
        }
        let swapped =
            !has_call(lhs) && !has_call(rhs) && registers_needed(rhs) > registers_needed(lhs);
        let (first, second) = if swapped { (rhs, lhs) } else { (lhs, rhs) };
        self.expr(first, reg)?;
        let other = if constant(second) == Some(0) {
            R0
        } else {
            let other = next(reg, second)?;
            self.expr(second, other)?;
            other
        };
        let (a, b) = if swapped { (other, reg) } else { (reg, other) };
        self.emit(Instruction::Alu { op, dst: out, a, b });
        Ok(())
    }
}
