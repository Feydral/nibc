use crate::ast::Type;
use crate::semantics::Checker;
use crate::semantics::ty::Ty;
use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;

const POINTER_SIZE: u64 = 2;

impl Checker {
    pub(super) fn sizeof(&mut self, ty: &Type, span: Span) -> Option<Ty> {
        if let Type::Struct {
            name,
            span: name_span,
        } = ty
        {
            let is_variable = self.scopes.iter().any(|scope| scope.contains_key(name));
            if is_variable && !self.struct_ids.contains_key(name) {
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
        let size = self.size_of(ty, &mut Vec::new())?;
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

    fn size_of(&self, ty: Ty, visiting: &mut Vec<usize>) -> Option<u64> {
        match ty {
            Ty::Uint8 | Ty::Bool => Some(1),
            Ty::Uint16 => Some(2),
            Ty::Ptr(_) => Some(POINTER_SIZE),
            Ty::Array(id) => {
                let (elem, len) = self.arrays[id];
                Some(self.size_of(elem, visiting)?.saturating_mul(len as u64))
            }
            Ty::Struct(id) => {
                if visiting.contains(&id) {
                    return None;
                }
                visiting.push(id);
                let mut total = 0u64;
                for field in &self.structs[id].fields {
                    total = total.saturating_add(self.size_of(field.ty?, visiting)?);
                }
                visiting.pop();
                Some(total)
            }
            Ty::Lit(_) => None,
        }
    }
}
