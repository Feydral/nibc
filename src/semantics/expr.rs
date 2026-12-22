use crate::ast::expr::Expr;
use crate::ast::ops::{BinaryOp, UnaryOp};
use crate::semantics::ty::Ty;
use crate::semantics::{Checker, Signature};
use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;

impl Checker {
    pub(super) fn expr(&mut self, expr: &Expr) -> Option<Ty> {
        match expr {
            Expr::Int { value, .. } => Some(Ty::Lit(Some(*value))),
            Expr::Bool { .. } => Some(Ty::Bool),
            Expr::Var { name, span } => self.use_var(name, *span),
            Expr::Unary { op, operand, span } => {
                let (operand_ty, lvalue) = self.expr_place(operand);
                self.unary(*op, operand, operand_ty, lvalue, *span)
            }
            Expr::Cast { operand, ty, span } => {
                let operand_ty = self.expr(operand);
                let target = self.resolve_type(ty);
                let (Some(target), Some(from)) = (target, operand_ty) else {
                    return target;
                };
                if target.is_aggregate() || from.is_aggregate() {
                    let message = format!(
                        "cannot cast '{}' to '{}'",
                        self.ty_name(from),
                        self.ty_name(target)
                    );
                    self.diagnostics.push(
                        Diagnostic::new(message, *span)
                            .with_help("structs and arrays cannot be converted with 'as'"),
                    );
                    return None;
                }
                if target == Ty::Bool && from != Ty::Bool {
                    let message = format!("cannot cast '{}' to 'bool'", self.ty_name(from));
                    self.diagnostics.push(
                        Diagnostic::new(message, *span)
                            .with_help("use a comparison like 'x != 0' to get a 'bool'"),
                    );
                } else if target.is_ptr() && !from.is_number() {
                    let message = format!(
                        "cannot cast '{}' to '{}'",
                        self.ty_name(from),
                        self.ty_name(target)
                    );
                    self.diagnostics.push(
                        Diagnostic::new(message, *span)
                            .with_help("pointers can only be cast to and from integers"),
                    );
                }
                Some(target)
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
            Expr::Sizeof { ty, span } => self.sizeof(ty, *span),
            Expr::Field { .. } | Expr::Index { .. } => self.expr_place(expr).0,
            Expr::ArrayLit { .. } | Expr::ArrayRepeat { .. } => {
                self.diagnostics.push(
                    Diagnostic::new(
                        "an array literal needs a known array type here",
                        expr.span(),
                    )
                    .with_help(
                        "assign it to an array first, for example 'uint8[4] a = [1, 2, 3];'",
                    ),
                );
                self.array_literal(expr, None);
                None
            }
            Expr::MethodCall {
                receiver,
                name,
                name_span,
                args,
                span,
            } => self.method_call(receiver, name, *name_span, args, *span, true),
            Expr::StaticCall {
                owner,
                owner_span,
                name,
                name_span,
                args,
                span,
            } => self.static_call(owner, *owner_span, name, *name_span, args, *span, true),
            Expr::Struct {
                name,
                name_span,
                fields,
                span,
            } => self.struct_literal(name, *name_span, fields, *span),
        }
    }

    fn unary(
        &mut self,
        op: UnaryOp,
        expr: &Expr,
        operand: Option<Ty>,
        lvalue: bool,
        span: Span,
    ) -> Option<Ty> {
        match op {
            UnaryOp::Not => {
                if let Some(ty) = operand {
                    if ty != Ty::Bool {
                        let name = self.ty_name(ty);
                        self.diagnostics.push(
                            Diagnostic::new(
                                format!("operator '!' needs a 'bool' operand, found '{}'", name),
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
                ty @ (Ty::Struct(_) | Ty::Array(_)) => {
                    let message =
                        format!("operator '~' cannot be applied to '{}'", self.ty_name(ty));
                    let help = format!(
                        "a {} has no numeric value, use its {} instead",
                        ty.kind(),
                        ty.parts()
                    );
                    self.diagnostics
                        .push(Diagnostic::new(message, span).with_help(help));
                    None
                }
                Ty::Ptr(_) => {
                    self.diagnostics.push(
                        Diagnostic::new(
                            format!(
                                "operator '~' cannot be applied to '{}'",
                                self.ty_name(operand?)
                            ),
                            span,
                        )
                        .with_help("convert it with 'as uint16' first"),
                    );
                    None
                }
                Ty::Lit(_) => Some(Ty::Lit(None)),
                ty => Some(ty),
            },
            UnaryOp::AddrOf => {
                if is_this(expr) {
                    self.diagnostics.push(
                        Diagnostic::new("cannot take the address of 'this'", span)
                            .with_help("'this' is already a pointer to the value of the call"),
                    );
                    return None;
                }
                if !lvalue {
                    self.diagnostics.push(
                        Diagnostic::new("cannot take the address of this expression", span)
                            .with_help(
                                "only variables, fields and dereferenced pointers have an address",
                            ),
                    );
                    return None;
                }
                Some(self.ptr_to(operand?))
            }
            UnaryOp::Deref => match operand? {
                Ty::Ptr(id) => Some(self.types.ptrs[id]),
                ty => {
                    let message = format!("cannot dereference '{}'", self.ty_name(ty));
                    self.diagnostics.push(
                        Diagnostic::new(message, span)
                            .with_help("only pointers can be dereferenced"),
                    );
                    None
                }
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
        if matches!(op, BinaryOp::Add | BinaryOp::Sub) && (l.is_ptr() || r.is_ptr()) {
            return self.pointer_arithmetic(op, (l, lhs), (r, rhs));
        }
        match op {
            BinaryOp::And | BinaryOp::Or => {
                for (ty, operand) in [(l, lhs), (r, rhs)] {
                    if ty != Ty::Bool {
                        let name = self.ty_name(ty);
                        self.diagnostics.push(
                            Diagnostic::new(
                                format!(
                                    "operator '{}' needs 'bool' operands, found '{}'",
                                    op.as_str(),
                                    name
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
                if l.is_aggregate() || r.is_aggregate() {
                    for (ty, operand) in [(l, lhs), (r, rhs)] {
                        if ty.is_aggregate() {
                            let message = format!(
                                "operator '{}' cannot be applied to '{}'",
                                op.as_str(),
                                self.ty_name(ty)
                            );
                            let help = format!("compare the {} one by one instead", ty.parts());
                            self.diagnostics
                                .push(Diagnostic::new(message, operand.span()).with_help(help));
                        }
                    }
                    return Some(Ty::Bool);
                }
                self.unify(op, (l, lhs), (r, rhs));
                Some(Ty::Bool)
            }
            _ => {
                if !self.require_numbers(op, [(l, lhs), (r, rhs)]) {
                    return fallback;
                }
                if matches!(op, BinaryOp::Div | BinaryOp::Mod) && r == Ty::Lit(Some(0)) {
                    self.zero_divisor(op.as_str(), rhs);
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

    pub(super) fn zero_divisor(&mut self, op: &str, divisor: &Expr) {
        let name = if op.starts_with('/') {
            "division"
        } else {
            "modulo"
        };
        self.diagnostics.push(
            Diagnostic::new(format!("{} by zero", name), divisor.span())
                .with_help("the right side must not be 0"),
        );
    }

    fn require_numbers(&mut self, op: BinaryOp, operands: [(Ty, &Expr); 2]) -> bool {
        let mut ok = true;
        for (ty, operand) in operands {
            if !ty.is_number() {
                ok = false;
                let message = format!(
                    "operator '{}' cannot be applied to '{}'",
                    op.as_str(),
                    self.ty_name(ty)
                );
                let help = match ty {
                    Ty::Struct(_) | Ty::Array(_) => format!(
                        "a {} has no numeric value, use its {} instead",
                        ty.kind(),
                        ty.parts()
                    ),
                    Ty::Ptr(_) => "convert it with 'as uint16' first".to_string(),
                    _ => "use 'as uint8' to convert a 'bool' to a number".to_string(),
                };
                self.diagnostics
                    .push(Diagnostic::new(message, operand.span()).with_help(help));
            }
        }
        ok
    }

    fn pointer_arithmetic(
        &mut self,
        op: BinaryOp,
        left: (Ty, &Expr),
        right: (Ty, &Expr),
    ) -> Option<Ty> {
        let (l, lhs) = left;
        let (r, rhs) = right;
        match (l, r) {
            (Ty::Ptr(_), offset) if offset.is_number() => Some(l),
            (offset, Ty::Ptr(_)) if offset.is_number() && op == BinaryOp::Add => Some(r),
            _ => {
                let message = format!(
                    "operator '{}' cannot be applied to '{}' and '{}'",
                    op.as_str(),
                    self.ty_name(l),
                    self.ty_name(r)
                );
                self.diagnostics.push(
                    Diagnostic::new(message, lhs.span().to(rhs.span()))
                        .with_help("a pointer can only be combined with a number"),
                );
                None
            }
        }
    }

    fn unify(&mut self, op: BinaryOp, left: (Ty, &Expr), right: (Ty, &Expr)) -> Option<Ty> {
        let (l, lhs) = left;
        let (r, rhs) = right;
        match (l, r) {
            (Ty::Lit(_), Ty::Lit(_)) => Some(Ty::Lit(None)),
            (Ty::Lit(Some(0)), ptr @ Ty::Ptr(_)) | (ptr @ Ty::Ptr(_), Ty::Lit(Some(0))) => {
                Some(ptr)
            }
            (Ty::Lit(value), ty) if ty.max_value().is_some() => {
                self.check_fits(value, ty, lhs);
                Some(ty)
            }
            (ty, Ty::Lit(value)) if ty.max_value().is_some() => {
                self.check_fits(value, ty, rhs);
                Some(ty)
            }
            (a, b) if a == b => Some(a),
            (a, b) => {
                let span = lhs.span().to(rhs.span());
                let message = format!(
                    "mismatched types for '{}': '{}' and '{}'",
                    op.as_str(),
                    self.ty_name(a),
                    self.ty_name(b)
                );
                self.diagnostics.push(
                    Diagnostic::new(message, span)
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
                    format!("literal {} does not fit into '{}'", value, ty.as_str()),
                    operand.span(),
                )
                .with_help(format!(
                    "'{}' holds values from 0 to {}",
                    ty.as_str(),
                    max
                )),
            );
        }
    }

    pub(super) fn expect_type(&mut self, expected: Ty, actual: Option<Ty>, expr: &Expr) {
        let Some(actual) = actual else {
            return;
        };
        match actual {
            Ty::Lit(Some(0)) if expected.is_ptr() => {}
            Ty::Lit(value) if expected.max_value().is_some() => {
                self.check_fits(value, expected, expr)
            }
            ty if ty == expected => {}
            ty => {
                let expected_name = self.ty_name(expected);
                let help = if expected.is_array() && ty.is_array() {
                    "arrays need the same element type and the same size".to_string()
                } else if expected.is_aggregate() || ty.is_aggregate() {
                    "structs and arrays cannot be converted, only the same type can be assigned"
                        .to_string()
                } else if expected == Ty::Bool {
                    "use a comparison like 'x != 0' to get a 'bool'".to_string()
                } else if expected.is_ptr() && ty.is_ptr() {
                    "pointers to different types cannot be converted".to_string()
                } else if expected.is_ptr() && ty == Ty::Bool {
                    "a 'bool' cannot be converted to a pointer".to_string()
                } else if ty == Ty::Bool {
                    format!("use 'as {}' to convert a 'bool' to a number", expected_name)
                } else {
                    format!("convert with 'as {}'", expected_name)
                };
                let message = format!(
                    "mismatched types: expected '{}', found '{}'",
                    expected_name,
                    self.ty_name(ty)
                );
                self.diagnostics
                    .push(Diagnostic::new(message, expr.span()).with_help(help));
            }
        }
    }

    pub(super) fn expr_place(&mut self, expr: &Expr) -> (Option<Ty>, bool) {
        match expr {
            Expr::Var { .. }
            | Expr::Unary {
                op: UnaryOp::Deref, ..
            } => (self.expr(expr), true),
            Expr::Field {
                base,
                name,
                name_span,
                span,
            } => {
                let (base_ty, lvalue) = self.expr_place(base);
                (self.field_type(base_ty, name, *name_span, *span), lvalue)
            }
            Expr::Index { base, index, span } => {
                let (base_ty, base_lvalue) = self.expr_place(base);
                let index_ty = self.expr(index);
                let lvalue = base_lvalue || matches!(base_ty, Some(Ty::Ptr(_)));
                (self.index_type(base_ty, index_ty, index, *span), lvalue)
            }
            _ => (self.expr(expr), false),
        }
    }

    pub(super) fn expr_expecting(&mut self, expr: &Expr, expected: Option<Ty>) -> Option<Ty> {
        match expr {
            Expr::ArrayLit { .. } | Expr::ArrayRepeat { .. } => self.array_literal(expr, expected),
            _ => self.expr(expr),
        }
    }

    pub(super) fn eval_args(
        &mut self,
        args: &[Expr],
        params: Option<&[Option<Ty>]>,
    ) -> Vec<Option<Ty>> {
        let mut types = Vec::new();
        for (index, arg) in args.iter().enumerate() {
            let expected = params
                .and_then(|params| params.get(index))
                .copied()
                .flatten();
            types.push(self.expr_expecting(arg, expected));
        }
        types
    }

    pub(super) fn call(
        &mut self,
        name: &str,
        name_span: Span,
        args: &[Expr],
        span: Span,
        as_value: bool,
    ) -> Option<Ty> {
        if name == "main" {
            self.diagnostics
                .push(Diagnostic::new("'main' cannot be called", name_span));
        }
        let Some(signature) = self.signatures.get(name) else {
            self.diagnostics.push(Diagnostic::new(
                format!("call to undefined function '{}'", name),
                name_span,
            ));
            self.eval_args(args, None);
            return None;
        };
        let signature = signature.clone();
        let arg_types = self.eval_args(args, Some(&signature.params));
        self.finish_call(name, signature, args, arg_types, span, as_value)
    }

    pub(super) fn finish_call(
        &mut self,
        name: &str,
        signature: Signature,
        args: &[Expr],
        arg_types: Vec<Option<Ty>>,
        span: Span,
        as_value: bool,
    ) -> Option<Ty> {
        let param_count = signature.params.len();
        if args.len() == param_count {
            for ((arg, arg_ty), param) in args.iter().zip(arg_types).zip(signature.params) {
                if let Some(expected) = param {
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
        if as_value && signature.returns_void {
            self.diagnostics.push(
                Diagnostic::new(
                    format!("function '{}' returns 'void' and has no value", name),
                    span,
                )
                .with_help("call it as a statement instead, for example 'f();'"),
            );
        }
        signature.return_type
    }

    pub(super) fn use_var(&mut self, name: &str, span: Span) -> Option<Ty> {
        if let Some(ty) = self.scopes.iter().rev().find_map(|scope| scope.get(name)) {
            return *ty;
        }
        if name == "this" {
            self.diagnostics.push(
                Diagnostic::new("'this' can only be used inside a method", span).with_help(
                    "declare the method with 'this', for example 'uint8 Player::name(this)'",
                ),
            );
            return None;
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

pub(super) fn is_this(expr: &Expr) -> bool {
    matches!(expr, Expr::Var { name, .. } if name == "this")
}
