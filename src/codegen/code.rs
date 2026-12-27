use std::collections::HashMap;

use crate::codegen::isa::{Flag, Instruction, Reg};
use crate::codegen::memory::{Layout, Slot, locate};
use crate::codegen::regions::Region;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Label(pub usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Code {
    Instruction(Instruction),
    Load {
        dst: Reg,
        slot: Slot,
    },
    Store {
        src: Reg,
        slot: Slot,
        scratch: Reg,
    },
    Label(Label),
    Jump(Label),
    Branch(Flag, Label),
    Call(Label),
    Address {
        dst: Reg,
        slot: Slot,
        high: bool,
    },
    AddAddress {
        dst: Reg,
        slot: Slot,
    },
    Page {
        dst: Reg,
        region: Region,
    },
    Read {
        dst: Reg,
        a: Reg,
        region: Region,
        offset: u8,
    },
    Write {
        src: Reg,
        a: Reg,
        region: Region,
        offset: u8,
    },
}

pub fn lower(code: &[Code], layout: &Layout) -> Vec<Instruction> {
    let mut instructions = Vec::new();
    let mut targets = HashMap::new();
    let mut jumps = Vec::new();
    for item in code {
        match *item {
            Code::Instruction(instruction) => instructions.push(instruction),
            Code::Load { dst, slot } => {
                let (a, part, offset) = locate(layout.addresses[slot.0], dst, &mut instructions);
                instructions.push(Instruction::Rd {
                    dst,
                    a,
                    part,
                    offset,
                });
            }
            Code::Store { src, slot, scratch } => {
                let (a, part, offset) =
                    locate(layout.addresses[slot.0], scratch, &mut instructions);
                instructions.push(Instruction::Wrt {
                    src,
                    a,
                    part,
                    offset,
                });
            }
            Code::Address { dst, slot, high } => {
                let address = layout.addresses[slot.0];
                let imm = if high { address >> 8 } else { address } as u8;
                instructions.push(Instruction::Ldi { dst, imm });
            }
            Code::AddAddress { dst, slot } => {
                let imm = layout.addresses[slot.0] as u8;
                if imm != 0 {
                    instructions.push(Instruction::Adi { dst, imm });
                }
            }
            Code::Page { dst, region } => instructions.push(Instruction::Ldi {
                dst,
                imm: layout.pages[region.0],
            }),
            Code::Read {
                dst,
                a,
                region,
                offset,
            } => instructions.push(Instruction::Rd {
                dst,
                a,
                part: layout.pages[region.0],
                offset,
            }),
            Code::Write {
                src,
                a,
                region,
                offset,
            } => instructions.push(Instruction::Wrt {
                src,
                a,
                part: layout.pages[region.0],
                offset,
            }),
            Code::Label(label) => {
                targets.insert(label, instructions.len() as u16);
            }
            Code::Jump(label) => {
                jumps.push((instructions.len(), label));
                instructions.push(Instruction::Jmp { addr: 0 });
            }
            Code::Call(label) => {
                jumps.push((instructions.len(), label));
                instructions.push(Instruction::Call { addr: 0 });
            }
            Code::Branch(flag, label) => {
                jumps.push((instructions.len(), label));
                instructions.push(Instruction::Brh { flag, addr: 0 });
            }
        }
    }
    for (index, label) in jumps {
        if let Instruction::Jmp { addr }
        | Instruction::Call { addr }
        | Instruction::Brh { addr, .. } = &mut instructions[index]
        {
            *addr = targets[&label];
        }
    }
    instructions
}
