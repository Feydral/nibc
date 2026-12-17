pub mod flow;

use std::collections::{HashMap, HashSet};

use crate::ast::{
    Assign, AssignOp, BinaryOp, Block, ElseBranch, Expr, ForInit, Function, IfStmt, Program, Stmt,
    Type, UnaryOp, VarDecl,
};
use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ty {
    Uint8,
    Uint16,
    Bool,
    Lit(Option<u16>),
}

impl Ty {
    fn from_type(ty: Type) -> Option<Ty> {
        match ty {
            Type::Void => None,
            Type::Uint8 => Some(Ty::Uint8),
            Type::Uint16 => Some(Ty::Uint16),
            Type::Bool => Some(Ty::Bool),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Ty::Uint8 => "uint8",
            Ty::Uint16 => "uint16",
            Ty::Bool => "bool",
            Ty::Lit(_) => "integer",
        }
    }

    fn max_value(self) -> Option<u16> {
        match self {
            Ty::Uint8 => Some(u8::MAX as u16),
            Ty::Uint16 => Some(u16::MAX),
            Ty::Bool | Ty::Lit(_) => None,
        }
    }
}

struct Signature {
    params: Vec<Type>,
    return_type: Type,
}

struct Checker {
    scopes: Vec<HashMap<String, Type>>,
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
                params: function.params.iter().map(|param| param.ty).collect(),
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
        self.scopes.push(HashMap::new());
        for param in &function.params {
            self.declare("parameter", &param.name, param.ty, param.name_span);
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
        self.scopes.push(HashMap::new());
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
                let ty = self.expr(&while_stmt.condition);
                self.expect_bool(ty, &while_stmt.condition, "while");
                self.block(&while_stmt.body);
            }
            Stmt::DoWhile(do_while) => {
                self.block(&do_while.body);
                let ty = self.expr(&do_while.condition);
                self.expect_bool(ty, &do_while.condition, "do-while");
            }
            Stmt::For(for_stmt) => {
                self.scopes.push(HashMap::new());
                match &for_stmt.init {
                    ForInit::VarDecl(decl) => self.var_decl(decl),
                    ForInit::Assign(assign) => self.assign(assign),
                }
                let ty = self.expr(&for_stmt.condition);
                self.expect_bool(ty, &for_stmt.condition, "for");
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
            }) => {
                self.call(name, *name_span, args, *span, false);
            }
            Stmt::Expr(expr) => {
                self.expr(expr);
                self.diagnostics.push(
                    Diagnostic::new("expression has no effect", expr.span()).with_help(
                        "only function calls can be used as statements; did you mean an assignment like 'i += 1;'?",
                    ),
                );
            }
            Stmt::Return(ret) => {
                let value_ty = ret.value.as_ref().and_then(|value| self.expr(value));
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
                    (ty, Some(value)) => {
                        if let Some(expected) = Ty::from_type(ty) {
                            self.expect_type(expected, value_ty, value);
                        }
                    }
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
        let init_ty = self.expr(&decl.init);
        if let Some(expected) = Ty::from_type(decl.ty) {
            self.expect_type(expected, init_ty, &decl.init);
        }
        self.declare("variable", &decl.name, decl.ty, decl.name_span);
    }

    fn declare(&mut self, kind: &str, name: &str, ty: Type, span: Span) {
        let scope = self.scopes.last_mut().expect("scope stack is never empty");
        if scope.contains_key(name) {
            self.diagnostics.push(
                Diagnostic::new(
                    format!("{} '{}' is already declared in this scope", kind, name),
                    span,
                )
                .with_help("use a different name"),
            );
        } else {
            scope.insert(name.to_string(), ty);
        }
    }

    fn assign(&mut self, assign: &Assign) {
        let var_ty = self.use_var(&assign.name, assign.name_span);
        let value_ty = self.expr(&assign.value);
        let (Some(var_ty), Some(value_ty)) = (var_ty, value_ty) else {
            return;
        };
        if assign.op == AssignOp::Set {
            self.expect_type(var_ty, Some(value_ty), &assign.value);
            return;
        }
        let message = format!(
            "operator '{}' cannot be applied to 'bool'",
            assign.op.symbol()
        );
        if var_ty == Ty::Bool {
            self.diagnostics.push(
                Diagnostic::new(message, assign.name_span)
                    .with_help("a 'bool' variable can only be assigned with '='"),
            );
            return;
        }
        if value_ty == Ty::Bool {
            self.diagnostics.push(
                Diagnostic::new(message, assign.value.span())
                    .with_help("use 'as uint8' to convert a 'bool' to a number"),
            );
            return;
        }
        if !matches!(assign.op, AssignOp::Shl | AssignOp::Shr) {
            self.expect_type(var_ty, Some(value_ty), &assign.value);
        }
    }

    fn expect_type(&mut self, expected: Ty, actual: Option<Ty>, expr: &Expr) {
        let Some(actual) = actual else {
            return;
        };
        match actual {
            Ty::Lit(value) if expected != Ty::Bool => self.check_fits(value, expected, expr),
            ty if ty == expected => {}
            ty => {
                let help = if expected == Ty::Bool {
                    "use a comparison like 'x != 0' to get a 'bool'".to_string()
                } else if ty == Ty::Bool {
                    format!(
                        "use 'as {}' to convert a 'bool' to a number",
                        expected.name()
                    )
                } else {
                    format!("convert with 'as {}'", expected.name())
                };
                self.diagnostics.push(
                    Diagnostic::new(
                        format!(
                            "mismatched types: expected '{}', found '{}'",
                            expected.name(),
                            ty.name()
                        ),
                        expr.span(),
                    )
                    .with_help(help),
                );
            }
        }
    }

    fn expect_bool(&mut self, ty: Option<Ty>, condition: &Expr, keyword: &str) {
        let Some(ty) = ty else {
            return;
        };
        if ty != Ty::Bool {
            self.diagnostics.push(
                Diagnostic::new(
                    format!(
                        "condition of '{}' must be 'bool', found '{}'",
                        keyword,
                        ty.name()
                    ),
                    condition.span(),
                )
                .with_help("compare with '==' or '!=' to get a 'bool'"),
            );
        }
    }

    fn if_stmt(&mut self, if_stmt: &IfStmt) {
        let ty = self.expr(&if_stmt.condition);
        self.expect_bool(ty, &if_stmt.condition, "if");
        self.block(&if_stmt.then_block);
        match &if_stmt.else_branch {
            Some(ElseBranch::Block(block)) => self.block(block),
            Some(ElseBranch::If(nested)) => self.if_stmt(nested),
            None => {}
        }
    }

    fn expr(&mut self, expr: &Expr) -> Option<Ty> {
        match expr {
            Expr::Int { value, .. } => Some(Ty::Lit(Some(*value))),
            Expr::Bool { .. } => Some(Ty::Bool),
            Expr::Var { name, span } => self.use_var(name, *span),
            Expr::Unary { op, operand, span } => {
                let operand_ty = self.expr(operand);
                self.unary(*op, operand_ty, *span)
            }
            Expr::Cast { operand, ty, span } => {
                let operand_ty = self.expr(operand);
                let target = Ty::from_type(*ty);
                if let (Some(Ty::Bool), Some(from)) = (target, operand_ty) {
                    if from != Ty::Bool {
                        self.diagnostics.push(
                            Diagnostic::new(
                                format!("cannot cast '{}' to 'bool'", from.name()),
                                *span,
                            )
                            .with_help("use a comparison like 'x != 0' to get a 'bool'"),
                        );
                    }
                }
                target
            }
            Expr::Binary { op, lhs, rhs } => {
                let lhs_ty = self.expr(lhs);
                let rhs_ty = self.expr(rhs);
                self.binary(*op, (lhs_ty, lhs), (rhs_ty, rhs))
            }
            Expr::Call {
                name,
                name_span,
                args,
                span,
            } => self.call(name, *name_span, args, *span, true),
        }
    }

    fn unary(&mut self, op: UnaryOp, operand: Option<Ty>, span: Span) -> Option<Ty> {
        match op {
            UnaryOp::Not => {
                if let Some(ty) = operand {
                    if ty != Ty::Bool {
                        self.diagnostics.push(
                            Diagnostic::new(
                                format!(
                                    "operator '!' needs a 'bool' operand, found '{}'",
                                    ty.name()
                                ),
                                span,
                            )
                            .with_help("use '~' for the bitwise complement of a number"),
                        );
                    }
                }
                Some(Ty::Bool)
            }
            UnaryOp::BitNot => match operand? {
                Ty::Bool => {
                    self.diagnostics.push(
                        Diagnostic::new("operator '~' cannot be applied to 'bool'", span)
                            .with_help("use '!' to negate a 'bool'"),
                    );
                    None
                }
                Ty::Lit(_) => Some(Ty::Lit(None)),
                ty => Some(ty),
            },
        }
    }

    fn binary(
        &mut self,
        op: BinaryOp,
        left: (Option<Ty>, &Expr),
        right: (Option<Ty>, &Expr),
    ) -> Option<Ty> {
        let (left_ty, lhs) = left;
        let (right_ty, rhs) = right;
        let is_bool_result = matches!(
            op,
            BinaryOp::Lt
                | BinaryOp::Le
                | BinaryOp::Gt
                | BinaryOp::Ge
                | BinaryOp::Eq
                | BinaryOp::Ne
                | BinaryOp::And
                | BinaryOp::Or
        );
        let fallback = if is_bool_result { Some(Ty::Bool) } else { None };
        let (Some(l), Some(r)) = (left_ty, right_ty) else {
            return fallback;
        };
        match op {
            BinaryOp::And | BinaryOp::Or => {
                for (ty, operand) in [(l, lhs), (r, rhs)] {
                    if ty != Ty::Bool {
                        self.diagnostics.push(
                            Diagnostic::new(
                                format!(
                                    "operator '{}' needs 'bool' operands, found '{}'",
                                    op.symbol(),
                                    ty.name()
                                ),
                                operand.span(),
                            )
                            .with_help("compare with '==' or '!=' to get a 'bool'"),
                        );
                    }
                }
                Some(Ty::Bool)
            }
            BinaryOp::Eq | BinaryOp::Ne => {
                self.unify(op, (l, lhs), (r, rhs));
                Some(Ty::Bool)
            }
            _ => {
                if !self.require_numbers(op, [(l, lhs), (r, rhs)]) {
                    return fallback;
                }
                if matches!(op, BinaryOp::Shl | BinaryOp::Shr) {
                    return Some(match l {
                        Ty::Lit(_) => Ty::Lit(None),
                        typed => typed,
                    });
                }
                let unified = self.unify(op, (l, lhs), (r, rhs));
                if is_bool_result {
                    Some(Ty::Bool)
                } else {
                    unified
                }
            }
        }
    }

    fn require_numbers(&mut self, op: BinaryOp, operands: [(Ty, &Expr); 2]) -> bool {
        let mut ok = true;
        for (ty, operand) in operands {
            if ty == Ty::Bool {
                ok = false;
                self.diagnostics.push(
                    Diagnostic::new(
                        format!("operator '{}' cannot be applied to 'bool'", op.symbol()),
                        operand.span(),
                    )
                    .with_help("use 'as uint8' to convert a 'bool' to a number"),
                );
            }
        }
        ok
    }

    fn unify(&mut self, op: BinaryOp, left: (Ty, &Expr), right: (Ty, &Expr)) -> Option<Ty> {
        let (l, lhs) = left;
        let (r, rhs) = right;
        match (l, r) {
            (Ty::Lit(_), Ty::Lit(_)) => Some(Ty::Lit(None)),
            (Ty::Lit(value), ty) if ty != Ty::Bool => {
                self.check_fits(value, ty, lhs);
                Some(ty)
            }
            (ty, Ty::Lit(value)) if ty != Ty::Bool => {
                self.check_fits(value, ty, rhs);
                Some(ty)
            }
            (a, b) if a == b => Some(a),
            (a, b) => {
                let span = Span {
                    start: lhs.span().start,
                    end: rhs.span().end,
                };
                self.diagnostics.push(
                    Diagnostic::new(
                        format!(
                            "mismatched types for '{}': '{}' and '{}'",
                            op.symbol(),
                            a.name(),
                            b.name()
                        ),
                        span,
                    )
                    .with_help("both sides need the same type; convert one side with 'as'"),
                );
                None
            }
        }
    }

    fn check_fits(&mut self, value: Option<u16>, ty: Ty, operand: &Expr) {
        let (Some(value), Some(max)) = (value, ty.max_value()) else {
            return;
        };
        if value > max {
            self.diagnostics.push(
                Diagnostic::new(
                    format!("literal {} does not fit into '{}'", value, ty.name()),
                    operand.span(),
                )
                .with_help(format!(
                    "'{}' holds values from 0 to {}",
                    ty.name(),
                    max
                )),
            );
        }
    }

    fn call(
        &mut self,
        name: &str,
        name_span: Span,
        args: &[Expr],
        span: Span,
        as_value: bool,
    ) -> Option<Ty> {
        let arg_types: Vec<Option<Ty>> = args.iter().map(|arg| self.expr(arg)).collect();
        let Some(signature) = self.signatures.get(name) else {
            self.diagnostics.push(Diagnostic::new(
                format!("call to undefined function '{}'", name),
                name_span,
            ));
            return None;
        };
        let params = signature.params.clone();
        let param_count = params.len();
        let return_type = signature.return_type;
        if args.len() == param_count {
            for ((arg, arg_ty), param) in args.iter().zip(arg_types).zip(params) {
                if let Some(expected) = Ty::from_type(param) {
                    self.expect_type(expected, arg_ty, arg);
                }
            }
        } else {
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
        Ty::from_type(return_type)
    }

    fn use_var(&mut self, name: &str, span: Span) -> Option<Ty> {
        if let Some(ty) = self.scopes.iter().rev().find_map(|scope| scope.get(name)) {
            return Ty::from_type(*ty);
        }
        self.diagnostics.push(
            Diagnostic::new(format!("use of undeclared variable '{}'", name), span).with_help(
                format!(
                    "declare it first with '<type> {} = ...;' in an enclosing scope",
                    name
                ),
            ),
        );
        None
    }
}
