use crate::semantics::Checker;
use crate::semantics::expr::is_this;
use crate::semantics::ty::Ty;
use std::collections::HashMap;

use crate::ast::Block;
use crate::ast::expr::Expr;
use crate::ast::ops::AssignOp;
use crate::ast::stmt::{Assign, ElseBranch, ForInit, IfStmt, Stmt, VarDecl};
use crate::source::diagnostics::Diagnostic;

impl Checker {
    pub(super) fn block(&mut self, block: &Block) {
        self.scopes.push(HashMap::new());
        for stmt in &block.statements {
            self.stmt(stmt);
        }
        self.scopes.pop();
    }

    pub(super) fn stmt(&mut self, stmt: &Stmt) {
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
            Stmt::Expr(Expr::MethodCall {
                receiver,
                name,
                name_span,
                args,
                span,
            }) => {
                self.method_call(receiver, name, *name_span, args, *span, false);
            }
            Stmt::Expr(Expr::StaticCall {
                owner,
                owner_span,
                name,
                name_span,
                args,
                span,
            }) => {
                self.static_call(owner, *owner_span, name, *name_span, args, *span, false);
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
                let value_ty = ret
                    .value
                    .as_ref()
                    .and_then(|value| self.expr_expecting(value, self.return_type));
                match (self.returns_void, self.return_type, &ret.value) {
                    (true, _, Some(_)) => self.diagnostics.push(
                        Diagnostic::new("cannot return a value from a 'void' function", ret.span)
                            .with_help("use 'return;' or change the return type to 'uint8'"),
                    ),
                    (true, _, None) | (false, None, _) => {}
                    (false, Some(ty), None) => {
                        let help = format!(
                            "this function returns '{}', use 'return <value>;'",
                            self.ty_name(ty)
                        );
                        self.diagnostics.push(
                            Diagnostic::new("missing return value", ret.span).with_help(help),
                        );
                    }
                    (false, Some(expected), Some(value)) => {
                        self.expect_type(expected, value_ty, value);
                    }
                }
            }
        }
    }

    fn var_decl(&mut self, decl: &VarDecl) {
        let ty = self.resolve_type(&decl.ty);
        let init_ty = self.expr_expecting(&decl.init, ty);
        if let Some(expected) = ty {
            self.expect_type(expected, init_ty, &decl.init);
        }
        self.declare("variable", &decl.name, ty, decl.name_span);
    }

    fn assign(&mut self, assign: &Assign) {
        let (var_ty, lvalue) = self.expr_place(&assign.target);
        let value_ty = if assign.op == AssignOp::Set {
            self.expr_expecting(&assign.value, var_ty)
        } else {
            self.expr(&assign.value)
        };
        if is_this(&assign.target) {
            self.diagnostics.push(
                Diagnostic::new("cannot assign to 'this'", assign.target.span())
                    .with_help("'this' always points to the value the method was called on"),
            );
            return;
        }
        if !lvalue {
            self.diagnostics.push(
                Diagnostic::new("cannot assign to this expression", assign.target.span())
                    .with_help(
                        "only variables, fields and dereferenced pointers can be assigned to",
                    ),
            );
            return;
        }
        let (Some(var_ty), Some(value_ty)) = (var_ty, value_ty) else {
            return;
        };
        if assign.op == AssignOp::Set {
            self.expect_type(var_ty, Some(value_ty), &assign.value);
            return;
        }
        if var_ty.is_aggregate() || value_ty.is_aggregate() {
            let (ty, span) = if var_ty.is_aggregate() {
                (var_ty, assign.target.span())
            } else {
                (value_ty, assign.value.span())
            };
            let message = format!(
                "operator '{}' cannot be applied to '{}'",
                assign.op.as_str(),
                self.ty_name(ty)
            );
            let help = format!("a {} can only be assigned with '='", ty.kind());
            self.diagnostics
                .push(Diagnostic::new(message, span).with_help(help));
            return;
        }
        if var_ty.is_ptr() || value_ty.is_ptr() {
            let valid = var_ty.is_ptr()
                && value_ty.is_number()
                && matches!(assign.op, AssignOp::Add | AssignOp::Sub);
            if !valid {
                let message = format!(
                    "operator '{}' cannot be applied to '{}' and '{}'",
                    assign.op.as_str(),
                    self.ty_name(var_ty),
                    self.ty_name(value_ty)
                );
                self.diagnostics.push(
                    Diagnostic::new(message, assign.target.span().to(assign.value.span()))
                        .with_help("a pointer can only be offset by a number with '+=' and '-='"),
                );
            }
            return;
        }
        let message = format!(
            "operator '{}' cannot be applied to 'bool'",
            assign.op.as_str()
        );
        if var_ty == Ty::Bool {
            self.diagnostics.push(
                Diagnostic::new(message, assign.target.span())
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
        if matches!(assign.op, AssignOp::Div | AssignOp::Mod) && value_ty == Ty::Lit(Some(0)) {
            self.zero_divisor(assign.op.as_str(), &assign.value);
            return;
        }
        if !matches!(assign.op, AssignOp::Shl | AssignOp::Shr) {
            self.expect_type(var_ty, Some(value_ty), &assign.value);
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
                        self.ty_name(ty)
                    ),
                    condition.span(),
                )
                .with_help("compare with '==' or '!=' to get a 'bool'"),
            );
        }
    }
}
