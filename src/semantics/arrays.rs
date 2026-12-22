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
        let (elem, len) = match base {
            Ty::Array(id) => (self.types.arrays[id].0, Some(self.types.arrays[id].1)),
            Ty::Ptr(id) => (self.types.ptrs[id], None),
            _ => {
                let message = format!("cannot index '{}'", self.ty_name(base));
                self.diagnostics.push(
                    Diagnostic::new(message, span)
                        .with_help("only arrays and pointers can be indexed"),
                );
                return None;
            }
        };
        if let (Some(len), Some(Ty::Lit(Some(value)))) = (len, index) {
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

    pub(super) fn array_literal(&mut self, expr: &Expr, expected: Option<Ty>) -> Option<Ty> {
        let (elems, count): (Vec<&Expr>, usize) = match expr {
            Expr::ArrayLit { elems, .. } => (elems.iter().collect(), elems.len()),
            Expr::ArrayRepeat { value, count, .. } => (vec![value.as_ref()], *count as usize),
            _ => return None,
        };
        let target = match expected {
            Some(Ty::Array(id)) => Some(id),
            Some(ty) => {
                let message = format!(
                    "mismatched types: expected '{}', found an array literal",
                    self.ty_name(ty)
                );
                self.diagnostics.push(
                    Diagnostic::new(message, expr.span())
                        .with_help("an array literal can only be assigned to an array"),
                );
                None
            }
            None => None,
        };
        let elem_ty = target.map(|id| self.types.arrays[id].0);
        for elem in elems {
            let ty = self.expr_expecting(elem, elem_ty);
            if let Some(expected) = elem_ty {
                self.expect_type(expected, ty, elem);
            }
        }
        let id = target?;
        let len = self.types.arrays[id].1;
        if count != len as usize {
            let message = format!(
                "array literal has {} {}, but '{}' needs {}",
                count,
                if count == 1 { "element" } else { "elements" },
                self.ty_name(Ty::Array(id)),
                len
            );
            self.diagnostics.push(
                Diagnostic::new(message, expr.span())
                    .with_help(format!("the array needs exactly {} elements", len)),
            );
        }
        Some(Ty::Array(id))
    }
}
