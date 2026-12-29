use std::collections::{BTreeSet, HashMap};

use crate::ast::expr::Expr;
use crate::ast::{Function, Type};
use crate::codegen::code::{Code, Label};
use crate::codegen::expr::has_call;
use crate::codegen::isa::{AluOp, Instruction, R0, Reg};
use crate::codegen::memory::Slot;
use crate::codegen::places::Place;
use crate::codegen::pointers::{Binding, is_byte, is_pointer_type, size_of};
use crate::codegen::regions::Region;
use crate::codegen::{Generator, unsupported};
use crate::semantics::ty::Ty;
use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;

const STACK_DEPTH: usize = 16;
const ARGUMENT_REGISTERS: u8 = 6;
const PARAMETER_SCRATCH: Reg = Reg(7);
const THIS: usize = usize::MAX;

#[derive(Default)]
struct CallGraph {
    depths: HashMap<usize, usize>,
    active: BTreeSet<usize>,
    recursive: BTreeSet<usize>,
    leaves: BTreeSet<usize>,
}

impl CallGraph {
    fn depth(&mut self, id: usize, calls: &HashMap<usize, BTreeSet<usize>>) -> usize {
        if let Some(depth) = self.depths.get(&id) {
            return *depth;
        }
        self.active.insert(id);
        let mut depth = usize::from(self.leaves.contains(&id));
        for callee in calls.get(&id).into_iter().flatten() {
            if self.active.contains(callee) {
                self.recursive.insert(*callee);
            } else {
                depth = depth.max(self.depth(*callee, calls) + 1);
            }
        }
        self.active.remove(&id);
        self.depths.insert(id, depth);
        depth
    }
}

impl Generator<'_> {
    pub fn function_label(&mut self, id: usize) -> Label {
        if let Some(label) = self.function_labels.get(&id) {
            return *label;
        }
        let label = self.new_label();
        self.function_labels.insert(id, label);
        self.pending.push(id);
        label
    }

    pub fn function_id(&self, name: &str) -> usize {
        self.program
            .functions
            .iter()
            .position(|function| function.owner.is_none() && function.name == name)
            .expect("a checked program only calls existing functions")
    }

    pub fn return_region(&mut self, id: usize) -> Region {
        *self
            .return_regions
            .entry(id)
            .or_insert_with(|| self.regions.add())
    }

    fn parameter_region(&mut self, id: usize, index: usize) -> Region {
        *self
            .parameter_regions
            .entry((id, index))
            .or_insert_with(|| self.regions.add())
    }

    fn param_block(&mut self, id: usize, index: usize, ty: Ty) -> Slot {
        if let Some(block) = self.parameter_blocks.get(&(id, index)) {
            return *block;
        }
        let block = self.block_of(ty);
        self.parameter_blocks.insert((id, index), block);
        block
    }

    pub fn return_block(&mut self, id: usize, ty: Ty) -> Slot {
        if let Some(block) = self.return_blocks.get(&id) {
            return *block;
        }
        let block = self.block_of(ty);
        self.return_blocks.insert(id, block);
        block
    }

    pub fn aggregate_type(&self, ty: &Type) -> Option<Ty> {
        matches!(ty, Type::Struct { .. } | Type::Array { .. }).then(|| self.infer.resolve(ty))
    }

    fn takes_this(&self, id: usize) -> Option<Type> {
        let function = &self.program.functions[id];
        let owner = function.owner.as_ref()?;
        let ty = Type::Ptr(Box::new(Type::Struct {
            name: owner.name.clone(),
            span: owner.span,
        }));
        self.infer.takes_this(id).then_some(ty)
    }

    fn check_parameters(&self, id: usize, span: Span) -> Result<(), Diagnostic> {
        let params = &self.program.functions[id].params;
        let this = if self.takes_this(id).is_some() { 2 } else { 0 };
        let bytes: usize = this
            + params
                .iter()
                .filter(|param| self.aggregate_type(&param.ty).is_none())
                .map(|param| size_of(&param.ty) as usize)
                .sum::<usize>();
        if bytes > ARGUMENT_REGISTERS as usize {
            return Err(Diagnostic::new(
                format!(
                    "parameters take {} bytes, but only {} are supported",
                    bytes, ARGUMENT_REGISTERS
                ),
                span,
            ));
        }
        Ok(())
    }

    pub fn function(&mut self, id: usize) -> Result<(), Diagnostic> {
        let program = self.program;
        let function: &Function = &program.functions[id];
        let return_type = &function.return_type;
        if !(*return_type == Type::Void
            || size_of(return_type) == 2
            || is_byte(return_type)
            || self.aggregate_type(return_type).is_some())
        {
            return Err(unsupported("this return type", function.name_span));
        }
        self.check_parameters(id, function.name_span)?;
        self.current = id;
        self.labels.clear();
        self.push_scope();
        let label = self.function_label(id);
        self.place(label);
        let mut register = 1;
        if let Some(ty) = self.takes_this(id) {
            let Some(Binding::Pointer { low, high, region }) = self.declare("this", &ty) else {
                return Err(unsupported("this method", function.name_span));
            };
            let source = self.parameter_region(id, THIS);
            self.unify(region, source, function.name_span)?;
            self.store_parameter(&mut register, &[low, high]);
        }
        for (index, param) in function.params.iter().enumerate() {
            if let Some(ty) = self.aggregate_type(&param.ty) {
                let first = self.param_block(id, index, ty);
                self.infer.declare(&param.name, ty);
                let binding = match ty.is_struct() {
                    true => Binding::Struct { first },
                    false => Binding::Array { first },
                };
                self.bind(&param.name, Some(binding));
                continue;
            }
            match self.declare(&param.name, &param.ty) {
                Some(Binding::Byte(slot)) => self.store_parameter(&mut register, &[slot]),
                Some(Binding::Word { low, high }) => {
                    self.store_parameter(&mut register, &[low, high]);
                }
                Some(Binding::Pointer { low, high, region }) => {
                    let source = self.parameter_region(id, index);
                    self.unify(region, source, param.span)?;
                    self.store_parameter(&mut register, &[low, high]);
                }
                _ => return Err(unsupported("this parameter type", param.span)),
            }
        }
        self.block(&function.body.statements)?;
        self.pop_scope();
        self.emit(if id == self.main {
            Instruction::Hlt
        } else {
            Instruction::Ret
        });
        Ok(())
    }

    fn store_parameter(&mut self, register: &mut u8, slots: &[Slot]) {
        for &slot in slots {
            self.code.push(Code::Store {
                src: Reg(*register),
                slot,
                scratch: PARAMETER_SCRATCH,
            });
            *register += 1;
        }
    }

    fn scalar_argument(
        &mut self,
        id: usize,
        index: usize,
        arg: &Expr,
        reg: Reg,
    ) -> Result<u8, Diagnostic> {
        let program = self.program;
        let ty = &program.functions[id].params[index].ty;
        if is_pointer_type(ty) {
            let source = self.pointer(arg, reg, true)?;
            let target = self.parameter_region(id, index);
            self.unify(target, source, arg.span())?;
        } else if *ty == Type::Uint16 {
            self.word(arg, reg)?;
        } else {
            self.expr(arg, reg)?;
        }
        Ok(size_of(ty))
    }

    fn receiver_argument(&mut self, id: usize, receiver: &Expr) -> Result<(), Diagnostic> {
        let source = self.place_address(receiver, Reg(1), true, receiver.span())?;
        let target = self.parameter_region(id, THIS);
        self.unify(target, source, receiver.span())
    }

    fn arguments(
        &mut self,
        id: usize,
        receiver: Option<&Expr>,
        args: &[Expr],
    ) -> Result<(), Diagnostic> {
        let program = self.program;
        let params = &program.functions[id].params;
        let aggregates: Vec<Option<Ty>> =
            params.iter().map(|p| self.aggregate_type(&p.ty)).collect();
        let buffered = aggregates.iter().any(Option::is_some)
            && (id == self.current || args.iter().any(has_call) || receiver.is_some_and(has_call));
        if !buffered {
            for (index, (arg, ty)) in args.iter().zip(&aggregates).enumerate() {
                if let Some(ty) = *ty {
                    let block = self.param_block(id, index, ty);
                    self.initialize(Place::direct(block), ty, arg)?;
                }
            }
            let mut register = 1;
            if let Some(receiver) = receiver {
                self.receiver_argument(id, receiver)?;
                register += 2;
            }
            for (index, (arg, ty)) in args.iter().zip(&aggregates).enumerate() {
                if ty.is_none() {
                    register += self.scalar_argument(id, index, arg, Reg(register))?;
                }
            }
            return Ok(());
        }
        let mut scalars = Vec::new();
        let mut blocks = Vec::new();
        if let Some(receiver) = receiver {
            self.receiver_argument(id, receiver)?;
            scalars.extend(self.spill(Reg(1), 2, Reg(3)));
        }
        for (index, (arg, ty)) in args.iter().zip(&aggregates).enumerate() {
            if let Some(ty) = *ty {
                let temporary = self.block_of(ty);
                self.initialize(Place::direct(temporary), ty, arg)?;
                blocks.push((temporary, index, ty));
            } else {
                let size = self.scalar_argument(id, index, arg, Reg(1))?;
                scalars.extend(self.spill(Reg(1), size, Reg(3)));
            }
        }
        for (temporary, index, ty) in blocks {
            let block = self.param_block(id, index, ty);
            let size = self.infer.size_of(ty);
            self.copy(Place::direct(temporary), Place::direct(block), size);
        }
        for (register, slot) in (1..).zip(scalars) {
            self.code.push(Code::Load {
                dst: Reg(register),
                slot,
            });
        }
        Ok(())
    }

    fn spill(&mut self, first: Reg, count: u8, scratch: Reg) -> Vec<Slot> {
        (0..count)
            .map(|byte| {
                let slot = self.slots.add();
                self.code.push(Code::Store {
                    src: Reg(first.0 + byte),
                    slot,
                    scratch,
                });
                slot
            })
            .collect()
    }

    pub fn save(&mut self, above: Reg) -> Vec<(Reg, Slot)> {
        let saved: Vec<_> = (1..above.0)
            .map(|reg| (Reg(reg), self.slots.add()))
            .collect();
        for &(src, slot) in &saved {
            self.code.push(Code::Store {
                src,
                slot,
                scratch: above,
            });
        }
        saved
    }

    pub fn restore(&mut self, saved: &[(Reg, Slot)]) {
        for &(dst, slot) in saved {
            self.code.push(Code::Load { dst, slot });
        }
    }

    pub fn call(&mut self, expr: &Expr, dst: Reg) -> Result<usize, Diagnostic> {
        let (id, receiver, args, span) = match expr {
            Expr::Call {
                name,
                name_span,
                args,
                ..
            } => (Some(self.function_id(name)), None, args, *name_span),
            Expr::MethodCall {
                receiver,
                name,
                name_span,
                args,
                ..
            } => {
                let ty = self.infer.infer(receiver);
                let id = self.infer.method(ty, name);
                (id, Some(receiver.as_ref()), args, *name_span)
            }
            Expr::StaticCall {
                owner,
                name,
                name_span,
                args,
                ..
            } => (self.infer.associated(owner, name), None, args, *name_span),
            _ => return Err(unsupported("this call", expr.span())),
        };
        let Some(id) = id else {
            return Err(unsupported("this call", span));
        };
        if id == self.main {
            return Err(Diagnostic::new("'main' cannot be called", span));
        }
        self.check_parameters(id, span)?;
        let saved = self.save(dst);
        self.arguments(id, receiver, args)?;
        let label = self.function_label(id);
        self.calls.entry(self.current).or_default().insert(id);
        self.code.push(Code::Call(label));
        let return_type = &self.program.functions[id].return_type;
        let in_registers = *return_type != Type::Void && self.aggregate_type(return_type).is_none();
        if dst != Reg(1) && in_registers {
            for byte in (0..size_of(return_type)).rev() {
                self.emit(Instruction::Alu {
                    op: AluOp::Add,
                    dst: Reg(dst.0 + byte),
                    a: Reg(1 + byte),
                    b: R0,
                });
            }
        }
        self.restore(&saved);
        Ok(id)
    }

    pub fn call_warnings(&self) -> Vec<Diagnostic> {
        let mut graph = CallGraph::default();
        graph.leaves = self.routine_users.clone();
        let depth = graph.depth(self.main, &self.calls);
        let mut warnings: Vec<_> = graph
            .recursive
            .iter()
            .map(|&id| {
                let function = &self.program.functions[id];
                Diagnostic::warning(
                    format!("function '{}' is recursive", function.name),
                    function.name_span,
                )
                .with_help(format!(
                    "all recursion levels share the same variables, and calls only nest {} deep",
                    STACK_DEPTH
                ))
            })
            .collect();
        if depth > STACK_DEPTH {
            warnings.push(
                Diagnostic::warning(
                    format!(
                        "calls nest {} levels deep, but the call stack only holds {}",
                        depth, STACK_DEPTH
                    ),
                    self.program.functions[self.main].name_span,
                )
                .with_help("merge some functions to shorten the call chain"),
            );
        }
        warnings
    }
}
