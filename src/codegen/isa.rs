#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reg(pub u8);

pub const R0: Reg = Reg(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flag {
    Zero = 0,
    Carry = 1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AluOp {
    Add = 1,
    Sub = 2,
    And = 3,
    Or = 4,
    Xor = 5,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Instruction {
    Hlt,
    Alu {
        op: AluOp,
        dst: Reg,
        a: Reg,
        b: Reg,
    },
    Not {
        dst: Reg,
        a: Reg,
    },
    Rsh {
        dst: Reg,
        a: Reg,
    },
    Ldi {
        dst: Reg,
        imm: u8,
    },
    Adi {
        dst: Reg,
        imm: u8,
    },
    Jmp {
        addr: u16,
    },
    Brh {
        flag: Flag,
        addr: u16,
    },
    Call {
        addr: u16,
    },
    Ret,
    Rd {
        dst: Reg,
        a: Reg,
        part: u8,
        offset: u8,
    },
    Wrt {
        src: Reg,
        a: Reg,
        part: u8,
        offset: u8,
    },
}

impl Instruction {
    pub fn encode(self) -> u16 {
        match self {
            Instruction::Hlt => opcode(0),
            Instruction::Alu { op, dst, a, b } => {
                opcode(op as u16) | high(dst) | middle(a) | low(b)
            }
            Instruction::Not { dst, a } => opcode(6) | high(dst) | middle(a),
            Instruction::Rsh { dst, a } => opcode(7) | high(dst) | middle(a),
            Instruction::Ldi { dst, imm } => opcode(8) | high(dst) | imm as u16,
            Instruction::Adi { dst, imm } => opcode(9) | high(dst) | imm as u16,
            Instruction::Jmp { addr } => opcode(10) | address(addr),
            Instruction::Brh { flag, addr } => opcode(11) | (flag as u16) << 11 | address(addr),
            Instruction::Call { addr } => opcode(12) | address(addr),
            Instruction::Ret => opcode(13),
            Instruction::Rd {
                dst,
                a,
                part,
                offset,
            } => opcode(14) | high(dst) | middle(a) | memory(part, offset),
            Instruction::Wrt {
                src,
                a,
                part,
                offset,
            } => opcode(15) | high(src) | middle(a) | memory(part, offset),
        }
    }
}

fn opcode(value: u16) -> u16 {
    value << 12
}

fn high(reg: Reg) -> u16 {
    (reg.0 as u16 & 0b111) << 9
}

fn middle(reg: Reg) -> u16 {
    (reg.0 as u16 & 0b111) << 6
}

fn low(reg: Reg) -> u16 {
    (reg.0 as u16 & 0b111) << 3
}

fn address(addr: u16) -> u16 {
    addr & 0x7ff
}

fn memory(part: u8, offset: u8) -> u16 {
    (part as u16 & 0b11) << 4 | offset as u16 & 0xf
}
