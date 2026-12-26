use std::collections::HashMap;

use crate::codegen::memory::Slot;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region(pub usize);

#[derive(Default)]
struct Node {
    parent: Option<usize>,
    page: Option<u8>,
    members: Vec<Slot>,
}

#[derive(Default)]
pub struct Regions {
    nodes: Vec<Node>,
    owners: HashMap<Slot, Region>,
}

impl Regions {
    pub fn add(&mut self) -> Region {
        self.nodes.push(Node::default());
        Region(self.nodes.len() - 1)
    }

    pub fn fixed(&mut self, page: u8) -> Region {
        let region = self.add();
        self.nodes[region.0].page = Some(page);
        region
    }

    pub fn of_variable(&mut self, slot: Slot) -> Region {
        if let Some(region) = self.owners.get(&slot) {
            return *region;
        }
        let region = self.add();
        self.nodes[region.0].members.push(slot);
        self.owners.insert(slot, region);
        region
    }

    pub fn root(&self, region: Region) -> Region {
        let mut index = region.0;
        while let Some(parent) = self.nodes[index].parent {
            index = parent;
        }
        Region(index)
    }

    pub fn unify(&mut self, left: Region, right: Region) -> bool {
        let (left, right) = (self.root(left).0, self.root(right).0);
        if left == right {
            return true;
        }
        let (a, b) = (self.nodes[left].page, self.nodes[right].page);
        if a.is_some() && b.is_some() && a != b {
            return false;
        }
        self.nodes[right].parent = Some(left);
        self.nodes[left].page = a.or(b);
        let members = std::mem::take(&mut self.nodes[right].members);
        self.nodes[left].members.extend(members);
        true
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn page(&self, region: Region) -> Option<u8> {
        self.nodes[self.root(region).0].page
    }

    pub fn members(&self, region: Region) -> &[Slot] {
        &self.nodes[region.0].members
    }
}
