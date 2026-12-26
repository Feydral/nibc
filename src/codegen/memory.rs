use crate::codegen::isa::{Instruction, R0, Reg};

const DATA_SIZE: u16 = 1024;
const IO_END: u16 = 10;
const PAGE_SIZE: u16 = 256;
const DIRECT_SIZE: u16 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot(pub usize);

#[derive(Default)]
pub struct Slots {
    count: usize,
}

impl Slots {
    pub fn add(&mut self) -> Slot {
        self.count += 1;
        Slot(self.count - 1)
    }

    pub fn addresses(&self) -> Option<Vec<u16>> {
        let direct = |address: &u16| address % PAGE_SIZE < DIRECT_SIZE;
        let free = IO_END..DATA_SIZE;
        let addresses: Vec<u16> = free
            .clone()
            .filter(direct)
            .chain(free.filter(|address| !direct(address)))
            .take(self.count)
            .collect();
        (addresses.len() == self.count).then_some(addresses)
    }
}

pub fn locate(address: u16, scratch: Reg, instructions: &mut Vec<Instruction>) -> (Reg, u8, u8) {
    let part = (address / PAGE_SIZE) as u8;
    let low = (address % PAGE_SIZE) as u8;
    if (low as u16) < DIRECT_SIZE {
        return (R0, part, low);
    }
    instructions.push(Instruction::Ldi {
        dst: scratch,
        imm: low,
    });
    (scratch, part, 0)
}
