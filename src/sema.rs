use std::collections::HashSet;

use crate::ast::{Block, ElseBranch, Expr, IfStmt, Program, Stmt};
use crate::diagnostics::Diagnostic;
use crate::span::Span;

struct Checker {
    scopes: Vec<HashSet<String>>,
    diagnostics: Vec<Diagnostic>,
}

pub fn check(program: &Program) -> Vec<Diagnostic> {
    let mut checker = Checker {
        scopes: Vec::new(),
        diagnostics: Vec::new(),
    };
    checker.block(&program.main);
    checker.diagnostics
}

impl Checker {
    fn block(&mut self, block: &Block) {
        self.scopes.push(HashSet::new());
        for stmt in &block.statements {
            self.stmt(stmt);
        }
        self.scopes.pop();
    }

    fn stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::VarDecl(decl) => {
                self.expr(&decl.init);
                let scope = self.scopes.last_mut().expect("scope stack is never empty");
                if !scope.insert(decl.name.clone()) {
                    self.diagnostics.push(
                        Diagnostic::new(
                            format!("variable '{}' is already declared in this scope", decl.name),
                            decl.name_span,
                        )
                        .with_help("use a different name or assign to the existing variable"),
                    );
                }
            }
            Stmt::Assign(assign) => {
                self.use_var(&assign.name, assign.name_span);
                self.expr(&assign.value);
            }
            Stmt::If(if_stmt) => self.if_stmt(if_stmt),
            Stmt::While(while_stmt) => {
                self.expr(&while_stmt.condition);
                self.block(&while_stmt.body);
            }
            Stmt::Loop(loop_stmt) => self.block(&loop_stmt.body),
            Stmt::Block(block) => self.block(block),
            Stmt::Break(_) | Stmt::Continue(_) => {}
        }
    }

    fn if_stmt(&mut self, if_stmt: &IfStmt) {
        self.expr(&if_stmt.condition);
        self.block(&if_stmt.then_block);
        match &if_stmt.else_branch {
            Some(ElseBranch::Block(block)) => self.block(block),
            Some(ElseBranch::If(nested)) => self.if_stmt(nested),
            None => {}
        }
    }

    fn expr(&mut self, expr: &Expr) {
        match expr {
            Expr::Int { .. } => {}
            Expr::Var { name, span } => self.use_var(name, *span),
            Expr::Unary { operand, .. } => self.expr(operand),
            Expr::Binary { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
        }
    }

    fn use_var(&mut self, name: &str, span: Span) {
        if self.scopes.iter().any(|scope| scope.contains(name)) {
            return;
        }
        self.diagnostics.push(
            Diagnostic::new(format!("use of undeclared variable '{}'", name), span).with_help(
                format!(
                    "declare it first with 'uint8 {} = ...;' in an enclosing scope",
                    name
                ),
            ),
        );
    }
}
