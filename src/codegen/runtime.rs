use crate::codegen::Generator;
use crate::codegen::code::{Code, Label};
use crate::codegen::isa::{AluOp, Flag, Instruction, R0, Reg};
use crate::codegen::words::Pair;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Routine {
    Multiply8,
    Divide8,
    ShiftLeft8,
    ShiftRight8,
    Multiply16,
    Divide16,
    ShiftLeft16,
    ShiftRight16,
}

const fn words(low: u8) -> Pair {
    Pair {
        low: Reg(low),
        high: Reg(low + 1),
    }
}

const R1: Reg = Reg(1);
const R2: Reg = Reg(2);
const R3: Reg = Reg(3);
const R4: Reg = Reg(4);
const R5: Reg = Reg(5);
const R7: Reg = Reg(7);

impl Generator<'_> {
    pub fn call_routine(&mut self, routine: Routine) {
        let label = match self.routines.get(&routine) {
            Some(label) => *label,
            None => {
                let label = self.new_label();
                self.routines.insert(routine, label);
                label
            }
        };
        self.routine_users.insert(self.current);
        self.code.push(Code::Call(label));
    }

    pub fn emit_routines(&mut self) {
        for (routine, label) in self.routines.clone() {
            self.place(label);
            match routine {
                Routine::Multiply8 => self.multiply8(),
                Routine::Divide8 => self.divide8(),
                Routine::ShiftLeft8 => self.shift8(true),
                Routine::ShiftRight8 => self.shift8(false),
                Routine::Multiply16 => self.multiply16(),
                Routine::Divide16 => self.divide16(),
                Routine::ShiftLeft16 => self.shift16(true),
                Routine::ShiftRight16 => self.shift16(false),
            }
            self.emit(Instruction::Ret);
        }
    }

    fn when(&mut self, flag: Flag, target: Label) {
        self.code.push(Code::Branch(flag, target));
    }

    fn zero_test(&mut self, reg: Reg, target: Label) {
        self.alu(AluOp::Sub, R0, reg, R0);
        self.when(Flag::Zero, target);
    }

    fn add_immediate(&mut self, dst: Reg, imm: u8) {
        self.emit(Instruction::Adi { dst, imm });
    }

    fn shift_right(&mut self, dst: Reg, a: Reg) {
        self.emit(Instruction::Rsh { dst, a });
    }

    fn skip_if_even(&mut self, reg: Reg, temporary: Reg, even: Label) {
        self.shift_right(temporary, reg);
        self.alu(AluOp::Add, temporary, temporary, temporary);
        self.alu(AluOp::Sub, R0, reg, temporary);
        self.when(Flag::Zero, even);
    }

    pub fn double(&mut self, value: Pair) {
        let carry = self.new_label();
        let done = self.new_label();
        self.alu(AluOp::Add, value.low, value.low, value.low);
        self.when(Flag::Carry, carry);
        self.alu(AluOp::Add, value.high, value.high, value.high);
        self.jump(done);
        self.place(carry);
        self.alu(AluOp::Add, value.high, value.high, value.high);
        self.add_immediate(value.high, 1);
        self.place(done);
    }

    pub fn halve(&mut self, value: Pair, temporary: Reg) {
        let even = self.new_label();
        self.shift_right(value.low, value.low);
        self.skip_if_even(value.high, temporary, even);
        self.add_immediate(value.low, 128);
        self.place(even);
        self.shift_right(value.high, value.high);
    }

    fn multiply8(&mut self) {
        let repeat = self.new_label();
        let even = self.new_label();
        let done = self.new_label();
        self.emit(Instruction::Ldi { dst: R3, imm: 0 });
        self.place(repeat);
        self.zero_test(R2, done);
        self.skip_if_even(R2, R4, even);
        self.alu(AluOp::Add, R3, R3, R1);
        self.place(even);
        self.alu(AluOp::Add, R1, R1, R1);
        self.shift_right(R2, R2);
        self.jump(repeat);
        self.place(done);
        self.alu(AluOp::Add, R1, R3, R0);
    }

    fn divide8(&mut self) {
        let repeat = self.new_label();
        let over = self.new_label();
        let subtract = self.new_label();
        let next = self.new_label();
        let done = self.new_label();
        self.emit(Instruction::Ldi { dst: R3, imm: 0 });
        self.emit(Instruction::Ldi { dst: R4, imm: 8 });
        self.place(repeat);
        self.alu(AluOp::Add, R3, R3, R3);
        self.when(Flag::Carry, over);
        self.next_bit8();
        self.alu(AluOp::Sub, R0, R3, R2);
        self.when(Flag::Carry, subtract);
        self.jump(next);
        self.place(over);
        self.next_bit8();
        self.place(subtract);
        self.alu(AluOp::Sub, R3, R3, R2);
        self.add_immediate(R1, 1);
        self.place(next);
        self.add_immediate(R4, 255);
        self.when(Flag::Zero, done);
        self.jump(repeat);
        self.place(done);
    }

    fn next_bit8(&mut self) {
        let one = self.new_label();
        let done = self.new_label();
        self.alu(AluOp::Add, R1, R1, R1);
        self.when(Flag::Carry, one);
        self.jump(done);
        self.place(one);
        self.add_immediate(R3, 1);
        self.place(done);
    }

    fn shift8(&mut self, left: bool) {
        let repeat = self.new_label();
        let done = self.new_label();
        self.place(repeat);
        self.zero_test(R2, done);
        if left {
            self.alu(AluOp::Add, R1, R1, R1);
        } else {
            self.shift_right(R1, R1);
        }
        self.add_immediate(R2, 255);
        self.jump(repeat);
        self.place(done);
    }

    fn shift16(&mut self, left: bool) {
        let repeat = self.new_label();
        let done = self.new_label();
        self.place(repeat);
        self.zero_test(R3, done);
        if left {
            self.double(words(1));
        } else {
            self.halve(words(1), R4);
        }
        self.add_immediate(R3, 255);
        self.jump(repeat);
        self.place(done);
    }

    fn multiply16(&mut self) {
        let (a, b, result) = (words(1), words(3), words(5));
        let repeat = self.new_label();
        let even = self.new_label();
        let done = self.new_label();
        self.load_word(0, result);
        self.place(repeat);
        self.alu(AluOp::Or, R0, b.low, b.high);
        self.when(Flag::Zero, done);
        self.skip_if_even(b.low, R7, even);
        self.combine(AluOp::Add, result, a, result);
        self.place(even);
        self.double(a);
        self.halve(b, R7);
        self.jump(repeat);
        self.place(done);
        self.alu(AluOp::Add, a.low, result.low, R0);
        self.alu(AluOp::Add, a.high, result.high, R0);
    }

    fn divide16(&mut self) {
        let (number, divisor, rest) = (words(1), words(3), words(5));
        let repeat = self.new_label();
        let over = self.new_label();
        let same = self.new_label();
        let compared = self.new_label();
        let subtract = self.new_label();
        let next = self.new_label();
        let done = self.new_label();
        self.load_word(0, rest);
        self.emit(Instruction::Ldi { dst: R7, imm: 16 });
        self.place(repeat);
        self.alu(AluOp::Add, R0, rest.high, rest.high);
        self.when(Flag::Carry, over);
        self.next_bit16(number, rest);
        self.alu(AluOp::Sub, R0, rest.high, divisor.high);
        self.when(Flag::Zero, same);
        self.jump(compared);
        self.place(same);
        self.alu(AluOp::Sub, R0, rest.low, divisor.low);
        self.place(compared);
        self.when(Flag::Carry, subtract);
        self.jump(next);
        self.place(over);
        self.next_bit16(number, rest);
        self.place(subtract);
        self.combine(AluOp::Sub, rest, divisor, rest);
        self.add_immediate(number.low, 1);
        self.place(next);
        self.add_immediate(R7, 255);
        self.when(Flag::Zero, done);
        self.jump(repeat);
        self.place(done);
    }

    fn next_bit16(&mut self, number: Pair, rest: Pair) {
        let one = self.new_label();
        let done = self.new_label();
        self.double(rest);
        self.alu(AluOp::Add, R0, number.high, number.high);
        self.when(Flag::Carry, one);
        self.jump(done);
        self.place(one);
        self.add_immediate(R5, 1);
        self.place(done);
        self.double(number);
    }
}
