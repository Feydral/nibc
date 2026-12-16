use std::collections::{HashMap, HashSet};

use crate::ast::{
    Assign, Block, ElseBranch, Expr, ForInit, Function, IfStmt, Program, Stmt, Type, VarDecl,
};
use crate::diagnostics::Diagnostic;
use crate::flow;
use crate::span::Span;

struct Signature {
    param_count: usize,
    return_type: Type,
}

struct Checker {
    scopes: Vec<HashSet<String>>,
    signatures: HashMap<String, Signature>,
    labels: HashSet<String>,
    return_type: Type,
    diagnostics: Vec<Diagnostic>,
}

pub fn check(program: &Program) -> Vec<Diagnostic> {
    let mut checker = Checker {
        scopes: Vec::new(),
        signatures: HashMap::new(),
        labels: HashSet::new(),
        return_type: Type::Void,
        diagnostics: Vec::new(),
    };
    for function in &program.functions {
        if checker.signatures.contains_key(&function.name) {
            checker.diagnostics.push(
                Diagnostic::new(
                    format!("function '{}' is already defined", function.name),
                    function.name_span,
                )
                .with_help("use a different name"),
            );
            continue;
        }
        checker.signatures.insert(
            function.name.clone(),
            Signature {
                param_count: function.params.len(),
                return_type: function.return_type,
            },
        );
    }
    for function in &program.functions {
        checker.function(function);
    }
    checker.return_type = Type::Void;
    checker.start_labels(&program.main);
    checker.block(&program.main);
    checker.diagnostics
}

impl Checker {
    fn function(&mut self, function: &Function) {
        self.return_type = function.return_type;
        self.start_labels(&function.body);
        self.scopes.push(HashSet::new());
        for param in &function.params {
            self.declare("parameter", &param.name, param.name_span);
        }
        for stmt in &function.body.statements {
            self.stmt(stmt);
        }
        self.scopes.pop();
        if function.return_type != Type::Void && flow::falls_through(&function.body) {
            let end = function.body.span.end;
            self.diagnostics.push(
                Diagnostic::new(
                    format!(
                        "function '{}' can reach its end without returning a value",
                        function.name
                    ),
                    Span {
                        start: end - 1,
                        end,
                    },
                )
                .with_help("make sure every path ends with 'return <value>;'"),
            );
        }
    }

    fn block(&mut self, block: &Block) {
        self.scopes.push(HashSet::new());
        for stmt in &block.statements {
            self.stmt(stmt);
        }
        self.scopes.pop();
    }

    fn stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::VarDecl(decl) => self.var_decl(decl),
            Stmt::Assign(assign) => self.assign(assign),
            Stmt::If(if_stmt) => self.if_stmt(if_stmt),
            Stmt::While(while_stmt) => {
                self.expr(&while_stmt.condition);
                self.block(&while_stmt.body);
            }
            Stmt::DoWhile(do_while) => {
                self.block(&do_while.body);
                self.expr(&do_while.condition);
            }
            Stmt::For(for_stmt) => {
                self.scopes.push(HashSet::new());
                match &for_stmt.init {
                    ForInit::VarDecl(decl) => self.var_decl(decl),
                    ForInit::Assign(assign) => self.assign(assign),
                }
                self.expr(&for_stmt.condition);
                self.assign(&for_stmt.step);
                self.block(&for_stmt.body);
                self.scopes.pop();
            }
            Stmt::Loop(loop_stmt) => self.block(&loop_stmt.body),
            Stmt::Block(block) => self.block(block),
            Stmt::Break(_) | Stmt::Continue(_) | Stmt::Label(_) => {}
            Stmt::Goto(goto) => {
                if !self.labels.contains(&goto.label) {
                    self.diagnostics.push(
                        Diagnostic::new(
                            format!("goto to undefined label '{}'", goto.label),
                            goto.label_span,
                        )
                        .with_help("a label must be declared in the same function"),
                    );
                }
            }
            Stmt::Expr(Expr::Call {
                name,
                name_span,
                args,
                span,
            }) => self.call(name, *name_span, args, *span, false),
            Stmt::Expr(expr) => {
                self.expr(expr);
                self.diagnostics.push(
                    Diagnostic::new("expression has no effect", expr.span()).with_help(
                        "only function calls can be used as statements; did you mean an assignment like 'i += 1;'?",
                    ),
                );
            }
            Stmt::Return(ret) => {
                if let Some(value) = &ret.value {
                    self.expr(value);
                }
                match (self.return_type, &ret.value) {
                    (Type::Void, Some(_)) => self.diagnostics.push(
                        Diagnostic::new("cannot return a value from a 'void' function", ret.span)
                            .with_help("use 'return;' or change the return type to 'uint8'"),
                    ),
                    (Type::Void, None) => {}
                    (ty, None) => self.diagnostics.push(
                        Diagnostic::new("missing return value", ret.span).with_help(format!(
                            "this function returns '{}', use 'return <value>;'",
                            ty.name()
                        )),
                    ),
                    _ => {}
                }
            }
        }
    }

    fn start_labels(&mut self, body: &Block) {
        self.labels.clear();
        self.collect_labels(body);
    }

    fn collect_labels(&mut self, block: &Block) {
        for stmt in &block.statements {
            match stmt {
                Stmt::Label(label) => {
                    if !self.labels.insert(label.name.clone()) {
                        self.diagnostics.push(
                            Diagnostic::new(
                                format!(
                                    "label '{}' is already declared in this function",
                                    label.name
                                ),
                                label.span,
                            )
                            .with_help("use a different name"),
                        );
                    }
                }
                Stmt::Block(inner) => self.collect_labels(inner),
                Stmt::If(if_stmt) => self.collect_if_labels(if_stmt),
                Stmt::While(while_stmt) => self.collect_labels(&while_stmt.body),
                Stmt::DoWhile(do_while) => self.collect_labels(&do_while.body),
                Stmt::For(for_stmt) => self.collect_labels(&for_stmt.body),
                Stmt::Loop(loop_stmt) => self.collect_labels(&loop_stmt.body),
                _ => {}
            }
        }
    }

    fn collect_if_labels(&mut self, if_stmt: &IfStmt) {
        self.collect_labels(&if_stmt.then_block);
        match &if_stmt.else_branch {
            Some(ElseBranch::Block(block)) => self.collect_labels(block),
            Some(ElseBranch::If(nested)) => self.collect_if_labels(nested),
            None => {}
        }
    }

    fn var_decl(&mut self, decl: &VarDecl) {
        self.expr(&decl.init);
        self.declare("variable", &decl.name, decl.name_span);
    }

    fn declare(&mut self, kind: &str, name: &str, span: Span) {
        let scope = self.scopes.last_mut().expect("scope stack is never empty");
        if !scope.insert(name.to_string()) {
            self.diagnostics.push(
                Diagnostic::new(
                    format!("{} '{}' is already declared in this scope", kind, name),
                    span,
                )
                .with_help("use a different name"),
            );
        }
    }

    fn assign(&mut self, assign: &Assign) {
        self.use_var(&assign.name, assign.name_span);
        self.expr(&assign.value);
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
            Expr::Int { .. } | Expr::Bool { .. } => {}
            Expr::Var { name, span } => self.use_var(name, *span),
            Expr::Unary { operand, .. } | Expr::Cast { operand, .. } => self.expr(operand),
            Expr::Binary { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            Expr::Call {
                name,
                name_span,
                args,
                span,
            } => self.call(name, *name_span, args, *span, true),
        }
    }

    fn call(&mut self, name: &str, name_span: Span, args: &[Expr], span: Span, as_value: bool) {
        for arg in args {
            self.expr(arg);
        }
        let Some(signature) = self.signatures.get(name) else {
            self.diagnostics.push(Diagnostic::new(
                format!("call to undefined function '{}'", name),
                name_span,
            ));
            return;
        };
        let param_count = signature.param_count;
        let return_type = signature.return_type;
        if args.len() != param_count {
            self.diagnostics.push(Diagnostic::new(
                format!(
                    "function '{}' takes {} {}, but {} {} given",
                    name,
                    param_count,
                    if param_count == 1 {
                        "argument"
                    } else {
                        "arguments"
                    },
                    args.len(),
                    if args.len() == 1 { "was" } else { "were" },
                ),
                span,
            ));
        }
        if as_value && return_type == Type::Void {
            self.diagnostics.push(
                Diagnostic::new(
                    format!("function '{}' returns 'void' and has no value", name),
                    span,
                )
                .with_help("call it as a statement instead, for example 'f();'"),
            );
        }
    }

    fn use_var(&mut self, name: &str, span: Span) {
        if self.scopes.iter().any(|scope| scope.contains(name)) {
            return;
        }
        self.diagnostics.push(
            Diagnostic::new(format!("use of undeclared variable '{}'", name), span).with_help(
                format!(
                    "declare it first with '<type> {} = ...;' in an enclosing scope",
                    name
                ),
            ),
        );
    }
}
