use std::collections::HashMap;

use crate::codegen::isa::{Flag, Instruction, Reg};
use crate::codegen::memory::{Slot, locate};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Label(pub usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Code {
    Instruction(Instruction),
    Load { dst: Reg, slot: Slot },
    Store { src: Reg, slot: Slot, scratch: Reg },
    Label(Label),
    Jump(Label),
    Branch(Flag, Label),
    Call(Label),
}

pub fn lower(code: &[Code], addresses: &[u16]) -> Vec<Instruction> {
    let mut instructions = Vec::new();
    let mut targets = HashMap::new();
    let mut jumps = Vec::new();
    for item in code {
        match *item {
            Code::Instruction(instruction) => instructions.push(instruction),
            Code::Load { dst, slot } => {
                let (a, part, offset) = locate(addresses[slot.0], dst, &mut instructions);
                instructions.push(Instruction::Rd {
                    dst,
                    a,
                    part,
                    offset,
                });
            }
            Code::Store { src, slot, scratch } => {
                let (a, part, offset) = locate(addresses[slot.0], scratch, &mut instructions);
                instructions.push(Instruction::Wrt {
                    src,
                    a,
                    part,
                    offset,
                });
            }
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
