use std::collections::{BTreeSet, HashMap};
use std::ops::Range;

use crate::codegen::code::{Code, Label};
use crate::codegen::isa::Instruction;
use crate::codegen::memory::Slot;

pub struct Liveness {
    pub interference: Vec<BTreeSet<Slot>>,
    pub dead_stores: BTreeSet<usize>,
}

pub struct Functions<'a> {
    pub ranges: &'a HashMap<usize, Range<usize>>,
    pub labels: &'a HashMap<usize, Label>,
    pub calls: &'a HashMap<usize, BTreeSet<usize>>,
}

impl Functions<'_> {
    fn reachable(&self, start: usize) -> BTreeSet<usize> {
        let mut seen = BTreeSet::from([start]);
        let mut pending = vec![start];
        while let Some(id) = pending.pop() {
            for &callee in self.calls.get(&id).into_iter().flatten() {
                if seen.insert(callee) {
                    pending.push(callee);
                }
            }
        }
        seen
    }
}

fn successors(code: &[Code], index: usize, targets: &HashMap<Label, usize>) -> Vec<usize> {
    match code[index] {
        Code::Jump(label) => vec![targets[&label]],
        Code::Branch(_, label) => vec![targets[&label], index + 1],
        Code::Instruction(Instruction::Hlt | Instruction::Ret) => vec![],
        _ => vec![index + 1],
    }
}

fn live_after(
    code: &[Code],
    range: &Range<usize>,
    targets: &HashMap<Label, usize>,
    pinned: &BTreeSet<Slot>,
) -> Vec<BTreeSet<Slot>> {
    let mut before = vec![BTreeSet::new(); range.len()];
    let mut after = vec![BTreeSet::new(); range.len()];
    let mut changed = true;
    while changed {
        changed = false;
        for index in range.clone().rev() {
            let live: BTreeSet<Slot> = successors(code, index, targets)
                .into_iter()
                .filter(|next| range.contains(next))
                .flat_map(|next| before[next - range.start].iter().copied())
                .collect();
            let mut input = live.clone();
            match code[index] {
                Code::Load { slot, .. } if !pinned.contains(&slot) => {
                    input.insert(slot);
                }
                Code::Store { slot, .. } => {
                    input.remove(&slot);
                }
                _ => {}
            }
            let local = index - range.start;
            if input != before[local] {
                before[local] = input;
                changed = true;
            }
            after[local] = live;
        }
    }
    after
}

pub fn analyze(
    code: &[Code],
    functions: &Functions,
    pinned: &BTreeSet<Slot>,
    slot_count: usize,
) -> Liveness {
    let targets: HashMap<Label, usize> = code
        .iter()
        .enumerate()
        .filter_map(|(index, item)| match item {
            Code::Label(label) => Some((*label, index)),
            _ => None,
        })
        .collect();
    let callees: HashMap<Label, usize> = functions
        .labels
        .iter()
        .map(|(&id, &label)| (label, id))
        .collect();
    let owned: HashMap<usize, BTreeSet<Slot>> = functions
        .ranges
        .iter()
        .map(|(&id, range)| {
            let slots = code[range.clone()]
                .iter()
                .filter_map(|item| match item {
                    Code::Load { slot, .. } | Code::Store { slot, .. } => Some(*slot),
                    _ => None,
                })
                .filter(|slot| !pinned.contains(slot))
                .collect();
            (id, slots)
        })
        .collect();

    let mut liveness = Liveness {
        interference: vec![BTreeSet::new(); slot_count],
        dead_stores: BTreeSet::new(),
    };
    for range in functions.ranges.values() {
        let after = live_after(code, range, &targets, pinned);
        for index in range.clone() {
            let live = &after[index - range.start];
            match code[index] {
                Code::Store { slot, .. } if !pinned.contains(&slot) => {
                    if !live.contains(&slot) {
                        liveness.dead_stores.insert(index);
                        continue;
                    }
                    for &other in live {
                        liveness.connect(slot, other);
                    }
                }
                Code::Call(label) if callees.contains_key(&label) => {
                    for id in functions.reachable(callees[&label]) {
                        for &inner in &owned[&id] {
                            for &outer in live {
                                liveness.connect(inner, outer);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    liveness
}

impl Liveness {
    fn connect(&mut self, a: Slot, b: Slot) {
        if a != b {
            self.interference[a.0].insert(b);
            self.interference[b.0].insert(a);
        }
    }
}
