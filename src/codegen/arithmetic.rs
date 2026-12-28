use crate::ast::expr::Expr;
use crate::ast::ops::BinaryOp;
use crate::codegen::Generator;
use crate::codegen::code::Code;
use crate::codegen::expr::{constant, next};
use crate::codegen::isa::{AluOp, Flag, Instruction, R0, Reg};
use crate::codegen::runtime::Routine;
use crate::codegen::words::{Pair, pair};
use crate::source::diagnostics::Diagnostic;

pub fn is_arithmetic(op: BinaryOp) -> bool {
    matches!(
        op,
        BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod | BinaryOp::Shl | BinaryOp::Shr
    )
}

pub fn fold(op: BinaryOp, lhs: u16, rhs: u16) -> Option<u16> {
    match op {
        BinaryOp::Add => Some(lhs.wrapping_add(rhs)),
        BinaryOp::Sub => Some(lhs.wrapping_sub(rhs)),
        BinaryOp::BitAnd => Some(lhs & rhs),
        BinaryOp::BitOr => Some(lhs | rhs),
        BinaryOp::BitXor => Some(lhs ^ rhs),
        BinaryOp::Mul => Some(lhs.wrapping_mul(rhs)),
        BinaryOp::Div => lhs.checked_div(rhs),
        BinaryOp::Mod => lhs.checked_rem(rhs),
        BinaryOp::Shl => Some(lhs.checked_shl(rhs as u32).unwrap_or(0)),
        BinaryOp::Shr => Some(lhs.checked_shr(rhs as u32).unwrap_or(0)),
        _ => None,
    }
}

fn exponent(value: u16) -> Option<u16> {
    value
        .is_power_of_two()
        .then(|| value.trailing_zeros() as u16)
}

impl Generator<'_> {
    pub fn arithmetic(
        &mut self,
        op: BinaryOp,
        lhs: &Expr,
        rhs: &Expr,
        dst: Reg,
    ) -> Result<(), Diagnostic> {
        let (lhs, rhs) = if op == BinaryOp::Mul && constant(lhs).is_some() {
            (rhs, lhs)
        } else {
            (lhs, rhs)
        };
        if let Some(value) = constant(rhs) {
            let value = value as u16;
            match (op, exponent(value)) {
                (BinaryOp::Shl, _) => return self.shift_constant8(lhs, true, value, dst),
                (BinaryOp::Shr, _) => return self.shift_constant8(lhs, false, value, dst),
                (BinaryOp::Mul, _) => return self.multiply_constant8(lhs, value as u8, dst),
                (BinaryOp::Div, Some(bits)) => {
                    return self.shift_constant8(lhs, false, bits, dst);
                }
                (BinaryOp::Mod, Some(_)) => {
                    self.expr(lhs, dst)?;
                    let mask = next(dst, rhs)?;
                    self.emit(Instruction::Ldi {
                        dst: mask,
                        imm: value as u8 - 1,
                    });
                    self.alu(AluOp::And, dst, dst, mask);
                    return Ok(());
                }
                _ => {}
            }
        }
        let saved = self.save(dst);
        self.expr(lhs, Reg(1))?;
        if matches!(op, BinaryOp::Shl | BinaryOp::Shr) {
            self.shift_count(rhs, Reg(2))?;
        } else {
            self.expr(rhs, Reg(2))?;
        }
        let (routine, result) = match op {
            BinaryOp::Mul => (Routine::Multiply8, 1),
            BinaryOp::Div => (Routine::Divide8, 1),
            BinaryOp::Mod => (Routine::Divide8, 3),
            BinaryOp::Shl => (Routine::ShiftLeft8, 1),
            _ => (Routine::ShiftRight8, 1),
        };
        self.call_routine(routine);
        if dst != Reg(result) {
            self.alu(AluOp::Add, dst, Reg(result), R0);
        }
        self.restore(&saved);
        Ok(())
    }

    fn shift_constant8(
        &mut self,
        value: &Expr,
        left: bool,
        bits: u16,
        dst: Reg,
    ) -> Result<(), Diagnostic> {
        self.expr(value, dst)?;
        if bits >= 8 {
            self.emit(Instruction::Ldi { dst, imm: 0 });
            return Ok(());
        }
        for _ in 0..bits {
            if left {
                self.alu(AluOp::Add, dst, dst, dst);
            } else {
                self.emit(Instruction::Rsh { dst, a: dst });
            }
        }
        Ok(())
    }

    fn multiply_constant8(&mut self, value: &Expr, factor: u8, dst: Reg) -> Result<(), Diagnostic> {
        self.expr(value, dst)?;
        self.scale(dst, factor, value)
    }

    pub fn scale(&mut self, dst: Reg, factor: u8, value: &Expr) -> Result<(), Diagnostic> {
        if factor == 0 {
            self.emit(Instruction::Ldi { dst, imm: 0 });
            return Ok(());
        }
        let original = if factor.is_power_of_two() {
            R0
        } else {
            let original = next(dst, value)?;
            self.alu(AluOp::Add, original, dst, R0);
            original
        };
        for bit in (0..factor.ilog2()).rev() {
            self.alu(AluOp::Add, dst, dst, dst);
            if factor & (1 << bit) != 0 {
                self.alu(AluOp::Add, dst, dst, original);
            }
        }
        Ok(())
    }

    fn shift_count(&mut self, count: &Expr, reg: Reg) -> Result<(), Diagnostic> {
        if !self.is_wide(count) {
            return self.expr(count, reg);
        }
        self.word(count, reg)?;
        let high = next(reg, count)?;
        let small = self.new_label();
        self.alu(AluOp::Sub, R0, high, R0);
        self.code.push(Code::Branch(Flag::Zero, small));
        self.emit(Instruction::Ldi { dst: reg, imm: 255 });
        self.place(small);
        Ok(())
    }

    pub fn arithmetic_word(
        &mut self,
        op: BinaryOp,
        lhs: &Expr,
        rhs: &Expr,
        reg: Reg,
    ) -> Result<(), Diagnostic> {
        let dst = pair(reg, lhs)?;
        let (lhs, rhs) = if op == BinaryOp::Mul && self.word_literal(lhs).is_some() {
            (rhs, lhs)
        } else {
            (lhs, rhs)
        };
        if let Some(value) = self.word_literal(rhs) {
            match (op, exponent(value)) {
                (BinaryOp::Shl, _) => return self.shift_constant16(lhs, true, value, reg),
                (BinaryOp::Shr, _) => return self.shift_constant16(lhs, false, value, reg),
                (BinaryOp::Mul, Some(bits)) => {
                    return self.shift_constant16(lhs, true, bits, reg);
                }
                (BinaryOp::Div, Some(bits)) => {
                    return self.shift_constant16(lhs, false, bits, reg);
                }
                (BinaryOp::Mod, Some(_)) => {
                    self.word(lhs, reg)?;
                    let above = next(dst.high, rhs)?;
                    let mask = pair(above, rhs)?;
                    self.load_word(value - 1, mask);
                    self.alu(AluOp::And, dst.low, dst.low, mask.low);
                    self.alu(AluOp::And, dst.high, dst.high, mask.high);
                    return Ok(());
                }
                _ => {}
            }
        }
        let saved = self.save(reg);
        self.word(lhs, Reg(1))?;
        if matches!(op, BinaryOp::Shl | BinaryOp::Shr) {
            self.shift_count(rhs, Reg(3))?;
        } else {
            self.word(rhs, Reg(3))?;
        }
        let (routine, result) = match op {
            BinaryOp::Mul => (Routine::Multiply16, 1),
            BinaryOp::Div => (Routine::Divide16, 1),
            BinaryOp::Mod => (Routine::Divide16, 5),
            BinaryOp::Shl => (Routine::ShiftLeft16, 1),
            _ => (Routine::ShiftRight16, 1),
        };
        self.call_routine(routine);
        if reg != Reg(result) {
            self.alu(AluOp::Add, dst.high, Reg(result + 1), R0);
            self.alu(AluOp::Add, dst.low, Reg(result), R0);
        }
        self.restore(&saved);
        Ok(())
    }

    fn shift_constant16(
        &mut self,
        value: &Expr,
        left: bool,
        bits: u16,
        reg: Reg,
    ) -> Result<(), Diagnostic> {
        self.word(value, reg)?;
        let Pair { low, high } = pair(reg, value)?;
        if bits >= 16 {
            self.load_word(0, Pair { low, high });
            return Ok(());
        }
        if bits >= 8 {
            let (from, to) = if left { (low, high) } else { (high, low) };
            self.alu(AluOp::Add, to, from, R0);
            self.emit(Instruction::Ldi { dst: from, imm: 0 });
            for _ in 8..bits {
                if left {
                    self.alu(AluOp::Add, to, to, to);
                } else {
                    self.emit(Instruction::Rsh { dst: to, a: to });
                }
            }
            return Ok(());
        }
        for _ in 0..bits {
            if left {
                self.double(Pair { low, high });
            } else {
                let temporary = next(high, value)?;
                self.halve(Pair { low, high }, temporary);
            }
        }
        Ok(())
    }
}
