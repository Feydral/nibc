mod arithmetic;
mod arrays;
mod calls;
mod code;
mod expr;
mod flow;
pub mod isa;
mod liveness;
mod memory;
mod places;
mod pointers;
mod regions;
mod registers;
mod runtime;
mod words;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;

use crate::ast::expr::Expr;
use crate::ast::ops::{AssignOp, BinaryOp};
use crate::ast::stmt::{Assign, Stmt, VarDecl};
use crate::ast::{Program, Type};
use crate::codegen::code::{Code, Label};
use crate::codegen::expr::has_call;
use crate::codegen::flow::Loop;
use crate::codegen::isa::{AluOp, Instruction, Reg};
use crate::codegen::liveness::Functions;
use crate::codegen::memory::{Full, Layout, Slot, Slots};
use crate::codegen::places::Place;
use crate::codegen::pointers::{Binding, is_byte, is_pointer_type};
use crate::codegen::regions::{Region, Regions};
use crate::codegen::runtime::Routine;
use crate::semantics::infer::Infer;
use crate::semantics::info::Analysis;
use crate::semantics::ty::Ty;
use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;

const PROGRAM_SIZE: usize = 2048;
const VALUE: Reg = Reg(1);
const ADDRESS: Reg = Reg(2);

struct Generator<'a> {
    program: &'a Program,
    infer: Infer<'a>,
    main: usize,
    current: usize,
    code: Vec<Code>,
    slots: Slots,
    scopes: Vec<HashMap<String, Option<Binding>>>,
    regions: Regions,
    reserved: BTreeSet<u16>,
    parameter_regions: HashMap<(usize, usize), Region>,
    return_regions: HashMap<usize, Region>,
    stored_regions: Vec<(Ty, Region)>,
    parameter_blocks: HashMap<(usize, usize), Slot>,
    return_blocks: HashMap<usize, Slot>,
    routines: BTreeMap<Routine, Label>,
    routine_users: BTreeSet<usize>,
    ranges: HashMap<usize, Range<usize>>,
    labels: HashMap<String, Label>,
    label_count: usize,
    loops: Vec<Loop>,
    function_labels: HashMap<usize, Label>,
    pending: Vec<usize>,
    calls: HashMap<usize, BTreeSet<usize>>,
}

pub struct Output {
    pub instructions: Vec<Instruction>,
    pub warnings: Vec<Diagnostic>,
}

pub fn generate(program: &Program, analysis: &Analysis) -> Result<Output, Diagnostic> {
    let Some(main) = program
        .functions
        .iter()
        .position(|function| function.owner.is_none() && function.name == "main")
    else {
        return Err(Diagnostic::new("no 'main' function found", Span::new(0, 0))
            .with_help("add this: void main() { ... }"));
    };
    let main_span = program.functions[main].name_span;

    let mut generator = Generator {
        program,
        infer: Infer::new(analysis),
        main,
        current: main,
        code: Vec::new(),
        slots: Slots::default(),
        scopes: vec![HashMap::new()],
        regions: Regions::default(),
        reserved: BTreeSet::new(),
        parameter_regions: HashMap::new(),
        return_regions: HashMap::new(),
        stored_regions: Vec::new(),
        parameter_blocks: HashMap::new(),
        return_blocks: HashMap::new(),
        routines: BTreeMap::new(),
        routine_users: BTreeSet::new(),
        ranges: HashMap::new(),
        labels: HashMap::new(),
        label_count: 0,
        loops: Vec::new(),
        function_labels: HashMap::new(),
        pending: Vec::new(),
        calls: HashMap::new(),
    };
    for item in &program.statics {
        generator.declare(&item.name, &item.ty);
    }
    let static_count = generator.slots.count();
    generator.function_label(main);
    let mut next = 0;
    while let Some(&id) = generator.pending.get(next) {
        let start = generator.code.len();
        generator.function(id)?;
        generator.ranges.insert(id, start..generator.code.len());
        next += 1;
    }
    generator.emit_routines();

    let (code, layout) = generator.allocate(static_count).map_err(|full| {
        let message = match full {
            Full::Memory => "the variables do not fit into data memory",
            Full::Page => "the variables behind a pointer do not fit into one page of 256 bytes",
        };
        Diagnostic::new(message, main_span)
    })?;
    let instructions = code::lower(&code, &layout);
    if instructions.len() > PROGRAM_SIZE {
        return Err(Diagnostic::new(
            format!(
                "the program has {} instructions, but only {} fit",
                instructions.len(),
                PROGRAM_SIZE
            ),
            main_span,
        ));
    }
    Ok(Output {
        instructions,
        warnings: generator.call_warnings(),
    })
}

pub fn assemble(instructions: &[Instruction]) -> Vec<u8> {
    instructions
        .iter()
        .flat_map(|instruction| instruction.encode().to_be_bytes())
        .collect()
}

fn arithmetic_operator(op: AssignOp) -> Option<BinaryOp> {
    match op {
        AssignOp::Mul => Some(BinaryOp::Mul),
        AssignOp::Div => Some(BinaryOp::Div),
        AssignOp::Mod => Some(BinaryOp::Mod),
        AssignOp::Shl => Some(BinaryOp::Shl),
        AssignOp::Shr => Some(BinaryOp::Shr),
        _ => None,
    }
}

fn unsupported(what: &str, span: Span) -> Diagnostic {
    Diagnostic::new(
        format!("code generation for {} is not supported yet", what),
        span,
    )
}

fn span_of(stmt: &Stmt) -> Span {
    match stmt {
        Stmt::VarDecl(decl) => decl.span,
        Stmt::Assign(assign) => assign.span,
        Stmt::If(stmt) => stmt.span,
        Stmt::While(stmt) => stmt.span,
        Stmt::DoWhile(stmt) => stmt.span,
        Stmt::For(stmt) => stmt.span,
        Stmt::Loop(stmt) => stmt.span,
        Stmt::Block(block) => block.span,
        Stmt::Break(span) | Stmt::Continue(span) => *span,
        Stmt::Return(stmt) => stmt.span,
        Stmt::Label(label) => label.span,
        Stmt::Goto(stmt) => stmt.span,
        Stmt::Expr(expr) => expr.span(),
    }
}

impl Generator<'_> {
    fn allocate(&self, static_count: usize) -> Result<(Vec<Code>, Layout), Full> {
        let mut pinned: BTreeSet<Slot> = (0..static_count).map(Slot).collect();
        for region in (0..self.regions.len()).map(Region) {
            for &slot in self.regions.members(region) {
                pinned.extend((slot.0..slot.0 + self.slots.size(slot)).map(Slot));
            }
        }
        let functions = Functions {
            ranges: &self.ranges,
            labels: &self.function_labels,
            calls: &self.calls,
        };
        let count = self.slots.count();
        let liveness = liveness::analyze(&self.code, &functions, &pinned, count);
        let code: Vec<Code> = self
            .code
            .iter()
            .enumerate()
            .filter(|(index, _)| !liveness.dead_stores.contains(index))
            .map(|(_, item)| *item)
            .collect();
        let mut accesses = vec![0; count];
        for item in &code {
            if let Code::Load { slot, .. } | Code::Store { slot, .. } = item {
                accesses[slot.0] += 1;
            }
        }
        let layout =
            self.slots
                .layout(&self.regions, &self.reserved, &pinned, &liveness, &accesses)?;
        Ok((code, layout))
    }

    fn emit(&mut self, instruction: Instruction) {
        self.code.push(Code::Instruction(instruction));
    }

    fn declare(&mut self, name: &str, ty: &Type) -> Option<Binding> {
        let ty_info = self.infer.resolve(ty);
        self.infer.declare(name, ty_info);
        let binding = if is_byte(ty) {
            Some(Binding::Byte(self.slots.add()))
        } else if *ty == Type::Uint16 {
            let low = self.slots.add_block(2);
            Some(Binding::Word {
                low,
                high: Slot(low.0 + 1),
            })
        } else if is_pointer_type(ty) {
            let low = self.slots.add_block(2);
            Some(Binding::Pointer {
                low,
                high: Slot(low.0 + 1),
                region: self.regions.add(),
            })
        } else if ty_info.is_aggregate() {
            let first = self.block_of(ty_info);
            Some(match ty_info.is_struct() {
                true => Binding::Struct { first },
                false => Binding::Array { first },
            })
        } else {
            None
        };
        self.bind(name, binding);
        binding
    }

    fn block_of(&mut self, ty: Ty) -> Slot {
        let first = self.slots.add_block(self.infer.size_of(ty) as usize);
        self.regions.of_variable(first);
        first
    }

    fn bind(&mut self, name: &str, binding: Option<Binding>) {
        self.scopes
            .last_mut()
            .expect("scope stack is never empty")
            .insert(name.to_string(), binding);
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
        self.infer.push_scope();
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
        self.infer.pop_scope();
    }

    fn lookup(&self, name: &str) -> Option<Binding> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name))
            .copied()
            .expect("a checked program only uses declared variables")
    }

    fn variable(&self, name: &str, span: Span) -> Result<Slot, Diagnostic> {
        match self.lookup(name) {
            Some(Binding::Byte(slot)) => Ok(slot),
            _ => Err(unsupported("this type", span)),
        }
    }

    fn block(&mut self, statements: &[Stmt]) -> Result<(), Diagnostic> {
        self.push_scope();
        for stmt in statements {
            self.stmt(stmt)?;
        }
        self.pop_scope();
        Ok(())
    }

    fn stmt(&mut self, stmt: &Stmt) -> Result<(), Diagnostic> {
        match stmt {
            Stmt::VarDecl(decl) => self.var_decl(decl),
            Stmt::Assign(assign) => self.assign(assign),
            Stmt::Block(block) => self.block(&block.statements),
            Stmt::Return(stmt) => {
                if let Some(value) = &stmt.value {
                    let return_type = &self.program.functions[self.current].return_type;
                    if let Some(ty) = self.struct_type(return_type) {
                        let block = self.return_block(self.current, ty);
                        self.initialize(Place::direct(block), ty, value)?;
                    } else if *return_type == Type::Uint16 {
                        self.word(value, VALUE)?;
                    } else if is_pointer_type(return_type) {
                        let source = self.pointer(value, VALUE, true)?;
                        let target = self.return_region(self.current);
                        self.unify(target, source, stmt.span)?;
                    } else {
                        self.expr(value, VALUE)?;
                    }
                }
                self.emit(if self.current == self.main {
                    Instruction::Hlt
                } else {
                    Instruction::Ret
                });
                Ok(())
            }
            Stmt::Expr(
                call @ (Expr::Call { .. } | Expr::MethodCall { .. } | Expr::StaticCall { .. }),
            ) => self.call(call, VALUE).map(|_| ()),
            Stmt::If(stmt) => self.if_stmt(stmt),
            Stmt::While(stmt) => self.while_stmt(stmt),
            Stmt::DoWhile(stmt) => self.do_while_stmt(stmt),
            Stmt::For(stmt) => self.for_stmt(stmt),
            Stmt::Loop(stmt) => self.loop_stmt(stmt),
            Stmt::Break(_) => {
                self.jump(self.innermost_loop().exit);
                Ok(())
            }
            Stmt::Continue(_) => {
                self.jump(self.innermost_loop().next);
                Ok(())
            }
            Stmt::Label(label) => {
                let label = self.named_label(&label.name);
                self.place(label);
                Ok(())
            }
            Stmt::Goto(stmt) => {
                let label = self.named_label(&stmt.label);
                self.jump(label);
                Ok(())
            }
            _ => Err(unsupported("this statement", span_of(stmt))),
        }
    }

    fn var_decl(&mut self, decl: &VarDecl) -> Result<(), Diagnostic> {
        if is_pointer_type(&decl.ty) {
            let source = self.pointer(&decl.init, VALUE, true)?;
            if let Some(Binding::Pointer { low, high, region }) = self.declare(&decl.name, &decl.ty)
            {
                self.unify(region, source, decl.span)?;
                self.store_pair(low, high);
            }
            return Ok(());
        }
        if decl.ty == Type::Uint16 {
            self.word(&decl.init, VALUE)?;
            if let Some(Binding::Word { low, high }) = self.declare(&decl.name, &decl.ty) {
                self.store_pair(low, high);
            }
            return Ok(());
        }
        let ty = self.infer.resolve(&decl.ty);
        if ty.is_aggregate() {
            let first = self.block_of(ty);
            self.initialize(Place::direct(first), ty, &decl.init)?;
            self.infer.declare(&decl.name, ty);
            self.bind(
                &decl.name,
                Some(match ty.is_struct() {
                    true => Binding::Struct { first },
                    false => Binding::Array { first },
                }),
            );
            return Ok(());
        }
        if !is_byte(&decl.ty) {
            return Err(unsupported("this type", decl.name_span));
        }
        self.expr(&decl.init, VALUE)?;
        if let Some(Binding::Byte(slot)) = self.declare(&decl.name, &decl.ty) {
            self.store(slot);
        }
        Ok(())
    }

    fn assign(&mut self, assign: &Assign) -> Result<(), Diagnostic> {
        if let Some(op) = arithmetic_operator(assign.op) {
            if has_call(&assign.target) {
                return Err(unsupported("this operator on a call result", assign.span));
            }
            return self.assign(&Assign {
                op: AssignOp::Set,
                value: Expr::Binary {
                    op,
                    lhs: Box::new(assign.target.clone()),
                    rhs: Box::new(assign.value.clone()),
                },
                ..assign.clone()
            });
        }
        let Expr::Var { name, span } = &assign.target else {
            return self.assign_place(assign);
        };
        if matches!(
            self.lookup(name),
            Some(Binding::Array { .. } | Binding::Struct { .. })
        ) {
            return self.assign_place(assign);
        }
        let op = match assign.op {
            AssignOp::Set => None,
            AssignOp::Add => Some(AluOp::Add),
            AssignOp::Sub => Some(AluOp::Sub),
            AssignOp::BitAnd => Some(AluOp::And),
            AssignOp::BitOr => Some(AluOp::Or),
            AssignOp::BitXor => Some(AluOp::Xor),
            _ => return Err(unsupported("this operator", assign.span)),
        };
        match self.lookup(name) {
            Some(Binding::Pointer { low, high, region }) => {
                let source = match op {
                    Some(op) => self.offset(op, &assign.target, &assign.value, VALUE, true)?,
                    None => self.pointer(&assign.value, VALUE, true)?,
                };
                self.unify(region, source, assign.span)?;
                self.store_pair(low, high);
            }
            Some(Binding::Word { low, high }) => {
                match op {
                    Some(op) => self.word_binary(op, &assign.target, &assign.value, VALUE)?,
                    None => self.word(&assign.value, VALUE)?,
                }
                self.store_pair(low, high);
            }
            _ => {
                let slot = self.variable(name, *span)?;
                match op {
                    Some(op) => self.binary(op, &assign.target, &assign.value, VALUE, VALUE)?,
                    None => self.expr(&assign.value, VALUE)?,
                }
                self.store(slot);
            }
        }
        Ok(())
    }

    fn innermost_loop(&self) -> Loop {
        *self
            .loops
            .last()
            .expect("a checked program only breaks inside loops")
    }

    fn store_pair(&mut self, low: Slot, high: Slot) {
        for (src, slot) in [(Reg(1), low), (Reg(2), high)] {
            self.code.push(Code::Store {
                src,
                slot,
                scratch: Reg(3),
            });
        }
    }

    fn store(&mut self, slot: Slot) {
        self.code.push(Code::Store {
            src: VALUE,
            slot,
            scratch: ADDRESS,
        });
    }
}
