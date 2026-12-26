use std::collections::BTreeSet;

use crate::codegen::isa::{Instruction, R0, Reg};
use crate::codegen::regions::{Region, Regions};

const DATA_SIZE: u16 = 1024;
const IO_END: u16 = 10;
const PAGE_SIZE: u16 = 256;
const PAGES: u8 = 4;
const DIRECT_SIZE: u16 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Slot(pub usize);

pub struct Layout {
    pub addresses: Vec<u16>,
    pub pages: Vec<u8>,
}

#[derive(Default)]
pub struct Slots {
    count: usize,
}

impl Slots {
    pub fn add(&mut self) -> Slot {
        self.count += 1;
        Slot(self.count - 1)
    }

    pub fn layout(&self, regions: &Regions, reserved: &BTreeSet<u16>) -> Option<Layout> {
        let direct = |address: &u16| address % PAGE_SIZE < DIRECT_SIZE;
        let usable = (IO_END..DATA_SIZE).filter(|address| !reserved.contains(address));
        let mut free: Vec<u16> = usable
            .clone()
            .filter(direct)
            .chain(usable.filter(|address| !direct(address)))
            .collect();
        let mut addresses = vec![None; self.count];

        let mut groups: Vec<Region> = (0..regions.len())
            .map(Region)
            .filter(|&region| !regions.members(region).is_empty())
            .collect();
        groups.sort_by_key(|&region| {
            let size = regions.members(region).len();
            (regions.page(region).is_none(), usize::MAX - size)
        });
        for region in groups {
            let members = regions.members(region);
            let fits = |page: &u8| {
                let room = free.iter().filter(|&&a| a / PAGE_SIZE == *page as u16);
                room.count() >= members.len()
            };
            let page = match regions.page(region) {
                Some(page) => Some(page).filter(fits),
                None => (0..PAGES).find(fits),
            }?;
            for slot in members {
                let index = free.iter().position(|a| a / PAGE_SIZE == page as u16)?;
                addresses[slot.0] = Some(free.remove(index));
            }
        }

        let mut rest = free.into_iter();
        let addresses = addresses
            .into_iter()
            .map(|address| address.or_else(|| rest.next()))
            .collect::<Option<Vec<u16>>>()?;
        let pages = (0..regions.len())
            .map(Region)
            .map(|region| {
                let member = regions.members(regions.root(region)).first();
                regions
                    .page(region)
                    .or_else(|| member.map(|slot| (addresses[slot.0] / PAGE_SIZE) as u8))
                    .unwrap_or(0)
            })
            .collect();
        Some(Layout { addresses, pages })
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
