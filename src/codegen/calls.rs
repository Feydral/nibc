use std::collections::{BTreeSet, HashMap};

use crate::ast::expr::Expr;
use crate::ast::{Function, Type};
use crate::codegen::code::{Code, Label};
use crate::codegen::isa::{AluOp, Instruction, R0, Reg};
use crate::codegen::{Generator, unsupported};
use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;

const STACK_DEPTH: usize = 16;
const MAX_ARGUMENTS: usize = 6;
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

    pub fn function(&mut self, id: usize) -> Result<(), Diagnostic> {
        let program = self.program;
        let function: &Function = &program.functions[id];
        if !matches!(function.return_type, Type::Void | Type::Uint8 | Type::Bool) {
            return Err(unsupported("this return type", function.name_span));
        }
        if function.params.len() > MAX_ARGUMENTS {
            return Err(Diagnostic::new(
                format!("more than {} parameters are not supported", MAX_ARGUMENTS),
                function.name_span,
            ));
        }
        self.current = id;
        self.labels.clear();
        self.scopes.truncate(1);
        self.scopes.push(HashMap::new());
        let label = self.function_label(id);
        self.place(label);
        for (index, param) in function.params.iter().enumerate() {
            let Some(slot) = self.declare(&param.name, &param.ty) else {
                return Err(unsupported("this parameter type", param.span));
            };
            self.code.push(Code::Store {
                src: Reg(index as u8 + 1),
                slot,
                scratch: PARAMETER_SCRATCH,
            });
        }
        self.block(&function.body.statements)?;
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
        let id = self
            .program
            .functions
            .iter()
            .position(|function| function.owner.is_none() && function.name == name)
            .expect("a checked program only calls existing functions");
        if id == self.main {
            return Err(Diagnostic::new("'main' cannot be called", span));
        }
        if args.len() > MAX_ARGUMENTS {
            return Err(Diagnostic::new(
                format!("more than {} arguments are not supported", MAX_ARGUMENTS),
                span,
            ));
        }
        let saved: Vec<_> = (1..dst.0).map(|reg| (Reg(reg), self.slots.add())).collect();
        for &(src, slot) in &saved {
            self.code.push(Code::Store {
                src,
                slot,
                scratch: dst,
            });
        }
        for (index, arg) in args.iter().enumerate() {
            self.expr(arg, Reg(index as u8 + 1))?;
        }
        let label = self.function_label(id);
        self.calls.entry(self.current).or_default().insert(id);
        self.code.push(Code::Call(label));
        if dst != Reg(1) && self.program.functions[id].return_type != Type::Void {
            self.emit(Instruction::Alu {
                op: AluOp::Add,
                dst,
                a: Reg(1),
                b: R0,
            });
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
