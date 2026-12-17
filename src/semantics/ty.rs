use crate::ast::Type;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Ty {
    Uint8,
    Uint16,
    Bool,
    Lit(Option<u16>),
}

impl Ty {
    pub(super) fn from_type(ty: Type) -> Option<Ty> {
        match ty {
            Type::Void => None,
            Type::Uint8 => Some(Ty::Uint8),
            Type::Uint16 => Some(Ty::Uint16),
            Type::Bool => Some(Ty::Bool),
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Ty::Uint8 => "uint8",
            Ty::Uint16 => "uint16",
            Ty::Bool => "bool",
            Ty::Lit(_) => "integer",
        }
    }

    pub(super) fn max_value(self) -> Option<u16> {
        match self {
            Ty::Uint8 => Some(u8::MAX as u16),
            Ty::Uint16 => Some(u16::MAX),
            Ty::Bool | Ty::Lit(_) => None,
        }
    }
}
