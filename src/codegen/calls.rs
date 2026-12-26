use std::collections::{BTreeSet, HashMap};

use crate::ast::expr::Expr;
use crate::ast::{Function, Type};
use crate::codegen::code::{Code, Label};
use crate::codegen::isa::{AluOp, Instruction, R0, Reg};
use crate::codegen::pointers::{Binding, is_byte, is_byte_pointer, size_of};
use crate::codegen::regions::Region;
use crate::codegen::{Generator, unsupported};
use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;

const STACK_DEPTH: usize = 16;
const ARGUMENT_REGISTERS: u8 = 6;
const PARAMETER_SCRATCH: Reg = Reg(7);

#[derive(Default)]
struct CallGraph {
    depths: HashMap<usize, usize>,
    active: BTreeSet<usize>,
    recursive: BTreeSet<usize>,
}

impl CallGraph {
    fn depth(&mut self, id: usize, calls: &HashMap<usize, BTreeSet<usize>>) -> usize {
        if let Some(depth) = self.depths.get(&id) {
            return *depth;
        }
        self.active.insert(id);
        let mut depth = 0;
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

    fn check_parameters(&self, id: usize, span: Span) -> Result<(), Diagnostic> {
        let params = &self.program.functions[id].params;
        let bytes: usize = params.iter().map(|p| size_of(&p.ty) as usize).sum();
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
        if !(*return_type == Type::Void || size_of(return_type) == 2 || is_byte(return_type)) {
            return Err(unsupported("this return type", function.name_span));
        }
        self.check_parameters(id, function.name_span)?;
        self.current = id;
        self.labels.clear();
        self.push_scope();
        let label = self.function_label(id);
        self.place(label);
        let mut register = 1;
        for (index, param) in function.params.iter().enumerate() {
            let slots = match self.declare(&param.name, &param.ty) {
                Some(Binding::Byte(slot)) => vec![slot],
                Some(Binding::Word { low, high }) => vec![low, high],
                Some(Binding::Pointer { low, high, region }) => {
                    let source = self.parameter_region(id, index);
                    self.unify(region, source, param.span)?;
                    vec![low, high]
                }
                None => return Err(unsupported("this parameter type", param.span)),
            };
            for slot in slots {
                self.code.push(Code::Store {
                    src: Reg(register),
                    slot,
                    scratch: PARAMETER_SCRATCH,
                });
                register += 1;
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

    pub fn call(
        &mut self,
        name: &str,
        span: Span,
        args: &[Expr],
        dst: Reg,
    ) -> Result<(), Diagnostic> {
        let id = self.function_id(name);
        if id == self.main {
            return Err(Diagnostic::new("'main' cannot be called", span));
        }
        self.check_parameters(id, span)?;
        let saved: Vec<_> = (1..dst.0).map(|reg| (Reg(reg), self.slots.add())).collect();
        for &(src, slot) in &saved {
            self.code.push(Code::Store {
                src,
                slot,
                scratch: dst,
            });
        }
        let program = self.program;
        let mut register = 1;
        for (index, (param, arg)) in program.functions[id].params.iter().zip(args).enumerate() {
            if is_byte_pointer(&param.ty) {
                let source = self.pointer(arg, Reg(register), true)?;
                let target = self.parameter_region(id, index);
                self.unify(target, source, arg.span())?;
            } else if param.ty == Type::Uint16 {
                self.word(arg, Reg(register))?;
            } else {
                self.expr(arg, Reg(register))?;
            }
            register += size_of(&param.ty);
        }
        let label = self.function_label(id);
        self.calls.entry(self.current).or_default().insert(id);
        self.code.push(Code::Call(label));
        let return_type = &program.functions[id].return_type;
        if dst != Reg(1) && *return_type != Type::Void {
            for byte in (0..size_of(return_type)).rev() {
                self.emit(Instruction::Alu {
                    op: AluOp::Add,
                    dst: Reg(dst.0 + byte),
                    a: Reg(1 + byte),
                    b: R0,
                });
            }
        }
        for &(dst, slot) in &saved {
            self.code.push(Code::Load { dst, slot });
        }
        Ok(())
    }

    pub fn call_warnings(&self) -> Vec<Diagnostic> {
        let mut graph = CallGraph::default();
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
