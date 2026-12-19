use crate::ast::Type;
use crate::semantics::Checker;
use crate::source::diagnostics::Diagnostic;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Ty {
    Uint8,
    Uint16,
    Bool,
    Struct(usize),
    Lit(Option<u16>),
}

impl Ty {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Ty::Uint8 => Type::Uint8.as_str(),
            Ty::Uint16 => Type::Uint16.as_str(),
            Ty::Bool => Type::Bool.as_str(),
            Ty::Struct(_) => "struct",
            Ty::Lit(_) => "integer",
        }
    }

    pub(super) fn max_value(self) -> Option<u16> {
        match self {
            Ty::Uint8 => Some(u8::MAX as u16),
            Ty::Uint16 => Some(u16::MAX),
            Ty::Bool | Ty::Struct(_) | Ty::Lit(_) => None,
        }
    }

    pub(super) fn is_struct(self) -> bool {
        matches!(self, Ty::Struct(_))
    }
}

impl Checker {
    fn lookup_type(&self, ty: &Type) -> Result<Option<Ty>, Diagnostic> {
        match ty {
            Type::Void => Ok(None),
            Type::Uint8 => Ok(Some(Ty::Uint8)),
            Type::Uint16 => Ok(Some(Ty::Uint16)),
            Type::Bool => Ok(Some(Ty::Bool)),
            Type::Struct { name, span } => match self.struct_ids.get(name) {
                Some(&id) => Ok(Some(Ty::Struct(id))),
                None => Err(Diagnostic::new(format!("unknown type '{}'", name), *span)
                    .with_help(format!("declare it first with 'struct {} {{ ... }}'", name))),
            },
        }
    }

    pub(super) fn resolve_type(&mut self, ty: &Type) -> Option<Ty> {
        match self.lookup_type(ty) {
            Ok(ty) => ty,
            Err(diagnostic) => {
                self.diagnostics.push(diagnostic);
                None
            }
        }
    }

    pub(super) fn known_type(&self, ty: &Type) -> Option<Ty> {
        self.lookup_type(ty).ok().flatten()
    }

    pub(super) fn ty_name(&self, ty: Ty) -> String {
        match ty {
            Ty::Struct(id) => self.structs[id].name.clone(),
            ty => ty.as_str().to_string(),
        }
    }
}
