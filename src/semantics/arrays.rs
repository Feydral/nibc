use crate::ast::expr::Expr;
use crate::semantics::Checker;
use crate::semantics::ty::Ty;
use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;

impl Checker {
    pub(super) fn index_type(
        &mut self,
        base: Option<Ty>,
        index: Option<Ty>,
        index_expr: &Expr,
        span: Span,
    ) -> Option<Ty> {
        if let Some(index) = index.filter(|index| !index.is_number()) {
            let message = format!(
                "an array index must be a number, found '{}'",
                self.ty_name(index)
            );
            self.diagnostics.push(
                Diagnostic::new(message, index_expr.span())
                    .with_help("use a 'uint8' or 'uint16' value"),
            );
        }
        let base = base?;
        let Ty::Array(id) = base else {
            let message = format!("cannot index '{}'", self.ty_name(base));
            self.diagnostics
                .push(Diagnostic::new(message, span).with_help("only arrays can be indexed"));
            return None;
        };
        let (elem, len) = self.arrays[id];
        if let Some(Ty::Lit(Some(value))) = index {
            if value >= len {
                let message = format!(
                    "index {} is out of bounds for '{}'",
                    value,
                    self.ty_name(base)
                );
                self.diagnostics.push(
                    Diagnostic::new(message, index_expr.span())
                        .with_help(format!("valid indices are 0 to {}", len - 1)),
                );
            }
        }
        Some(elem)
    }
}
