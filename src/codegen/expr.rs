use crate::ast::Type;
use crate::ast::expr::Expr;
use crate::ast::ops::{BinaryOp, UnaryOp};
use crate::codegen::isa::{AluOp, Instruction, R0, Reg};
use crate::codegen::memory::Code;
use crate::codegen::{Generator, unsupported};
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

fn immediate(op: AluOp, value: u8) -> Option<u8> {
    match op {
        AluOp::Add => Some(value),
        AluOp::Sub => Some(value.wrapping_neg()),
        AluOp::And | AluOp::Or | AluOp::Xor => None,
    }
}

fn registers_needed(expr: &Expr) -> u8 {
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
        Expr::Unary { operand, .. } => registers_needed(operand),
        Expr::Binary { lhs, rhs, .. } => {
            let (lhs, rhs) = (registers_needed(lhs), registers_needed(rhs));
            if lhs == rhs {
                lhs.saturating_add(1)
            } else {
                lhs.max(rhs)
            }
        }
        _ => 1,
    }
}

fn next(reg: Reg, expr: &Expr) -> Result<Reg, Diagnostic> {
    if reg.0 < LAST_REGISTER {
        Ok(Reg(reg.0 + 1))
    } else {
        Err(Diagnostic::new("expression is too complex", expr.span())
            .with_help("split it into several variables"))
    }
}

impl Generator {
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
            } => self.expr(operand, dst)?,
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
            Expr::Binary { op, lhs, rhs } => {
                let Some(op) = alu_op(*op) else {
                    return Err(unsupported("this operator", expr.span()));
                };
                self.binary(op, lhs, rhs, dst)?;
            }
            _ => return Err(unsupported("this expression", expr.span())),
        }
        Ok(())
    }

    pub fn binary(
        &mut self,
        op: AluOp,
        lhs: &Expr,
        rhs: &Expr,
        dst: Reg,
    ) -> Result<(), Diagnostic> {
        if let Some(imm) = constant(rhs).and_then(|value| immediate(op, value)) {
            self.expr(lhs, dst)?;
            if imm != 0 {
                self.emit(Instruction::Adi { dst, imm });
            }
            return Ok(());
        }
        let swapped = registers_needed(rhs) > registers_needed(lhs);
        let (first, second) = if swapped { (rhs, lhs) } else { (lhs, rhs) };
        self.expr(first, dst)?;
        let other = if constant(second) == Some(0) {
            R0
        } else {
            let other = next(dst, second)?;
            self.expr(second, other)?;
            other
        };
        let (a, b) = if swapped { (other, dst) } else { (dst, other) };
        self.emit(Instruction::Alu { op, dst, a, b });
        Ok(())
    }
}
