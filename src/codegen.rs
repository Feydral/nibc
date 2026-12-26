mod code;
mod expr;
mod flow;
pub mod isa;
mod memory;

use std::collections::HashMap;

use crate::ast::expr::Expr;
use crate::ast::ops::AssignOp;
use crate::ast::stmt::{Assign, Stmt, VarDecl};
use crate::ast::{Program, Type};
use crate::codegen::code::{Code, Label};
use crate::codegen::flow::Loop;
use crate::codegen::isa::{AluOp, Instruction, Reg};
use crate::codegen::memory::{Slot, Slots};
use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;

const PROGRAM_SIZE: usize = 2048;
const VALUE: Reg = Reg(1);
const ADDRESS: Reg = Reg(2);

#[derive(Default)]
struct Generator {
    code: Vec<Code>,
    slots: Slots,
    scopes: Vec<HashMap<String, Option<Slot>>>,
    labels: HashMap<String, Label>,
    label_count: usize,
    loops: Vec<Loop>,
}

pub fn generate(program: &Program) -> Result<Vec<Instruction>, Diagnostic> {
    let Some(main) = program
        .functions
        .iter()
        .find(|function| function.owner.is_none() && function.name == "main")
    else {
        return Err(Diagnostic::new("no 'main' function found", Span::new(0, 0))
            .with_help("add this: void main() { ... }"));
    };

    let mut generator = Generator::default();
    generator.scopes.push(HashMap::new());
    for item in &program.statics {
        generator.declare(&item.name, &item.ty);
    }
    generator.block(&main.body.statements)?;
    generator.emit(Instruction::Hlt);

    let Some(addresses) = generator.slots.addresses() else {
        return Err(Diagnostic::new(
            "the program needs more than the available data memory",
            main.name_span,
        ));
    };
    let instructions = code::lower(&generator.code, &addresses);
    if instructions.len() > PROGRAM_SIZE {
        return Err(Diagnostic::new(
            format!(
                "the program has {} instructions, but only {} fit",
                instructions.len(),
                PROGRAM_SIZE
            ),
            main.name_span,
        ));
    }
    Ok(instructions)
}

pub fn assemble(instructions: &[Instruction]) -> Vec<u8> {
    instructions
        .iter()
        .flat_map(|instruction| instruction.encode().to_be_bytes())
        .collect()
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

impl Generator {
    fn emit(&mut self, instruction: Instruction) {
        self.code.push(Code::Instruction(instruction));
    }

    fn declare(&mut self, name: &str, ty: &Type) -> Option<Slot> {
        let slot = matches!(ty, Type::Uint8 | Type::Bool).then(|| self.slots.add());
        self.scopes
            .last_mut()
            .expect("scope stack is never empty")
            .insert(name.to_string(), slot);
        slot
    }

    fn variable(&self, name: &str, span: Span) -> Result<Slot, Diagnostic> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name))
            .copied()
            .expect("a checked program only uses declared variables")
            .ok_or_else(|| unsupported("this type", span))
    }

    fn block(&mut self, statements: &[Stmt]) -> Result<(), Diagnostic> {
        self.scopes.push(HashMap::new());
        for stmt in statements {
            self.stmt(stmt)?;
        }
        self.scopes.pop();
        Ok(())
    }

    fn stmt(&mut self, stmt: &Stmt) -> Result<(), Diagnostic> {
        match stmt {
            Stmt::VarDecl(decl) => self.var_decl(decl),
            Stmt::Assign(assign) => self.assign(assign),
            Stmt::Block(block) => self.block(&block.statements),
            Stmt::Return(stmt) if stmt.value.is_none() => {
                self.emit(Instruction::Hlt);
                Ok(())
            }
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
        if !matches!(decl.ty, Type::Uint8 | Type::Bool) {
            return Err(unsupported("this type", decl.name_span));
        }
        self.expr(&decl.init, VALUE)?;
        if let Some(slot) = self.declare(&decl.name, &decl.ty) {
            self.store(slot);
        }
        Ok(())
    }

    fn assign(&mut self, assign: &Assign) -> Result<(), Diagnostic> {
        let Expr::Var { name, span } = &assign.target else {
            return Err(unsupported("this assignment target", assign.target.span()));
        };
        let slot = self.variable(name, *span)?;
        let op = match assign.op {
            AssignOp::Set => None,
            AssignOp::Add => Some(AluOp::Add),
            AssignOp::Sub => Some(AluOp::Sub),
            AssignOp::BitAnd => Some(AluOp::And),
            AssignOp::BitOr => Some(AluOp::Or),
            AssignOp::BitXor => Some(AluOp::Xor),
            _ => return Err(unsupported("this operator", assign.span)),
        };
        match op {
            Some(op) => self.binary(op, &assign.target, &assign.value, VALUE, VALUE)?,
            None => self.expr(&assign.value, VALUE)?,
        }
        self.store(slot);
        Ok(())
    }

    fn innermost_loop(&self) -> Loop {
        *self
            .loops
            .last()
            .expect("a checked program only breaks inside loops")
    }

    fn store(&mut self, slot: Slot) {
        self.code.push(Code::Store {
            src: VALUE,
            slot,
            scratch: ADDRESS,
        });
    }
}
