use std::collections::{BTreeSet, HashMap};

use crate::codegen::isa::{Instruction, R0, Reg};
use crate::codegen::liveness::Liveness;
use crate::codegen::regions::{Region, Regions};

const DATA_SIZE: u16 = 1024;
const IO_END: u16 = 10;
const PAGE_SIZE: u16 = 256;
const PAGES: u8 = 4;
const DIRECT_SIZE: u16 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Slot(pub usize);

pub struct Layout {
    pub addresses: Vec<u16>,
    pub pages: Vec<u8>,
}

#[derive(Debug, Clone, Copy)]
pub enum Full {
    Memory,
    Page,
}

#[derive(Default)]
pub struct Slots {
    count: usize,
    blocks: HashMap<Slot, usize>,
}

impl Slots {
    pub fn add(&mut self) -> Slot {
        self.count += 1;
        Slot(self.count - 1)
    }

    pub fn add_block(&mut self, size: usize) -> Slot {
        let first = Slot(self.count);
        self.count += size;
        self.blocks.insert(first, size);
        first
    }

    pub fn size(&self, slot: Slot) -> usize {
        self.blocks.get(&slot).copied().unwrap_or(1)
    }

    pub fn count(&self) -> usize {
        self.count
    }

    pub fn layout(
        &self,
        regions: &Regions,
        reserved: &BTreeSet<u16>,
        pinned: &BTreeSet<Slot>,
        liveness: &Liveness,
        accesses: &[usize],
    ) -> Result<Layout, Full> {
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
        let total = |region: Region| -> usize {
            let members = regions.members(region);
            members.iter().map(|&slot| self.size(slot)).sum()
        };
        groups.sort_by_key(|&region| (regions.page(region).is_none(), usize::MAX - total(region)));
        for region in groups {
            let mut members = regions.members(region).to_vec();
            members.sort_by_key(|&slot| usize::MAX - self.size(slot));
            let pages = match regions.page(region) {
                Some(page) => page..page + 1,
                None => 0..PAGES,
            };
            let (rest, placed) = pages
                .into_iter()
                .find_map(|page| self.place(&members, page, free.clone()))
                .ok_or(Full::Page)?;
            free = rest;
            for (slot, address) in placed {
                for index in 0..self.size(slot) {
                    addresses[slot.0 + index] = Some(address + index as u16);
                }
            }
        }

        for &slot in pinned {
            if addresses[slot.0].is_none() {
                if free.is_empty() {
                    return Err(Full::Memory);
                }
                addresses[slot.0] = Some(free.remove(0));
            }
        }

        let mut shared: Vec<usize> = (0..self.count)
            .filter(|&slot| addresses[slot].is_none() && accesses[slot] > 0)
            .collect();
        shared.sort_by_key(|&slot| usize::MAX - accesses[slot]);
        for slot in shared {
            let taken: BTreeSet<u16> = liveness.interference[slot]
                .iter()
                .filter_map(|other| addresses[other.0])
                .collect();
            let free = free.iter().find(|a| !taken.contains(a));
            addresses[slot] = Some(*free.ok_or(Full::Memory)?);
        }
        let addresses: Vec<u16> = addresses
            .into_iter()
            .map(Option::unwrap_or_default)
            .collect();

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
        Ok(Layout { addresses, pages })
    }

    fn place(
        &self,
        members: &[Slot],
        page: u8,
        mut free: Vec<u16>,
    ) -> Option<(Vec<u16>, Vec<(Slot, u16)>)> {
        let start = page as u16 * PAGE_SIZE;
        let mut placed = Vec::new();
        for &slot in members {
            let size = self.size(slot) as u16;
            let address = if size == 1 {
                *free.iter().find(|&&a| a / PAGE_SIZE == page as u16)?
            } else {
                let fits = |first: &u16| (*first..*first + size).all(|a| free.contains(&a));
                let last = (start + PAGE_SIZE).checked_sub(size)?;
                (start + DIRECT_SIZE..=last)
                    .chain(start..start + DIRECT_SIZE)
                    .filter(|&first| first <= last)
                    .find(fits)?
            };
            free.retain(|&a| a < address || a >= address + size);
            placed.push((slot, address));
        }
        Some((free, placed))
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
