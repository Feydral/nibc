use super::Checker;
use super::ty::Ty;
use crate::ast::{BinaryOp, Expr, Type, UnaryOp};
use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;

impl Checker {
    pub(super) fn expr(&mut self, expr: &Expr) -> Option<Ty> {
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
                                format!("cannot cast '{}' to 'bool'", from.as_str()),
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
                                    ty.as_str()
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
                                    op.as_str(),
                                    ty.as_str()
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
                        format!("operator '{}' cannot be applied to 'bool'", op.as_str()),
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
                            op.as_str(),
                            a.as_str(),
                            b.as_str()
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
            Ty::Lit(value) if expected != Ty::Bool => self.check_fits(value, expected, expr),
            ty if ty == expected => {}
            ty => {
                let help = if expected == Ty::Bool {
                    "use a comparison like 'x != 0' to get a 'bool'".to_string()
                } else if ty == Ty::Bool {
                    format!(
                        "use 'as {}' to convert a 'bool' to a number",
                        expected.as_str()
                    )
                } else {
                    format!("convert with 'as {}'", expected.as_str())
                };
                self.diagnostics.push(
                    Diagnostic::new(
                        format!(
                            "mismatched types: expected '{}', found '{}'",
                            expected.as_str(),
                            ty.as_str()
                        ),
                        expr.span(),
                    )
                    .with_help(help),
                );
            }
        }
    }

    pub(super) fn call(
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

    pub(super) fn use_var(&mut self, name: &str, span: Span) -> Option<Ty> {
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
