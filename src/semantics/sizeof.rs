use crate::ast::Type;
use crate::semantics::Checker;
use crate::semantics::ty::Ty;
use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;

impl Checker {
    pub(super) fn sizeof(&mut self, ty: &Type, span: Span) -> Option<Ty> {
        if let Type::Struct {
            name,
            span: name_span,
        } = ty
        {
            let is_variable = self.scopes.iter().any(|scope| scope.contains_key(name));
            if is_variable && !self.types.struct_ids.contains_key(name) {
                self.diagnostics.push(
                    Diagnostic::new(
                        format!("'{}' is a variable, but sizeof only takes types", name),
                        *name_span,
                    )
                    .with_help("use the type of the variable, for example 'sizeof(uint8)'"),
                );
                return None;
            }
        }
        let ty = self.resolve_type(ty)?;
        let size = self.types.size_of(ty)?;
        if size > u16::MAX as u64 {
            self.diagnostics.push(
                Diagnostic::new(
                    format!("'{}' is too large for sizeof", self.ty_name(ty)),
                    span,
                )
                .with_help(format!(
                    "it needs {} bytes, but at most {} are supported",
                    size,
                    u16::MAX
                )),
            );
            return None;
        }
        Some(Ty::Lit(Some(size as u16)))
    }
}
