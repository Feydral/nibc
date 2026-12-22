use std::collections::HashMap;

use crate::ast::Type;
use crate::semantics::Checker;
use crate::source::diagnostics::Diagnostic;

pub const POINTER_SIZE: u64 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ty {
    Uint8,
    Uint16,
    Bool,
    Struct(usize),
    Ptr(usize),
    Array(usize),
    Lit(Option<u16>),
}

impl Ty {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Ty::Uint8 => Type::Uint8.as_str(),
            Ty::Uint16 => Type::Uint16.as_str(),
            Ty::Bool => Type::Bool.as_str(),
            Ty::Struct(_) => "struct",
            Ty::Ptr(_) => "pointer",
            Ty::Array(_) => "array",
            Ty::Lit(_) => "integer",
        }
    }

    pub fn max_value(self) -> Option<u16> {
        match self {
            Ty::Uint8 => Some(u8::MAX as u16),
            Ty::Uint16 => Some(u16::MAX),
            Ty::Bool | Ty::Struct(_) | Ty::Ptr(_) | Ty::Array(_) | Ty::Lit(_) => None,
        }
    }

    pub fn is_struct(self) -> bool {
        matches!(self, Ty::Struct(_))
    }

    pub fn is_array(self) -> bool {
        matches!(self, Ty::Array(_))
    }

    pub fn is_aggregate(self) -> bool {
        matches!(self, Ty::Struct(_) | Ty::Array(_))
    }

    pub(super) fn kind(self) -> &'static str {
        match self {
            Ty::Array(_) => "array",
            _ => "struct",
        }
    }

    pub(super) fn parts(self) -> &'static str {
        match self {
            Ty::Array(_) => "elements",
            _ => "fields",
        }
    }

    pub fn is_ptr(self) -> bool {
        matches!(self, Ty::Ptr(_))
    }

    pub fn is_number(self) -> bool {
        matches!(self, Ty::Uint8 | Ty::Uint16 | Ty::Lit(_))
    }
}

pub struct StructInfo {
    pub name: String,
    pub fields: Vec<FieldInfo>,
}

pub struct FieldInfo {
    pub name: String,
    pub ty: Option<Ty>,
}

pub struct FieldLayout {
    pub offset: u64,
    pub ty: Ty,
}

pub struct Types {
    pub structs: Vec<StructInfo>,
    pub struct_ids: HashMap<String, usize>,
    pub ptrs: Vec<Ty>,
    pub arrays: Vec<(Ty, u16)>,
}

impl Types {
    pub fn new() -> Self {
        Types {
            structs: Vec::new(),
            struct_ids: HashMap::new(),
            ptrs: Vec::new(),
            arrays: Vec::new(),
        }
    }

    pub fn lookup(&mut self, ty: &Type) -> Result<Option<Ty>, Diagnostic> {
        match ty {
            Type::Void => Ok(None),
            Type::Uint8 => Ok(Some(Ty::Uint8)),
            Type::Uint16 => Ok(Some(Ty::Uint16)),
            Type::Bool => Ok(Some(Ty::Bool)),
            Type::Array {
                elem,
                len,
                len_span,
            } => {
                let Some(elem_ty) = self.lookup(elem)? else {
                    return Ok(None);
                };
                if elem_ty.is_array() {
                    return Err(
                        Diagnostic::new("arrays of arrays are not supported", *len_span)
                            .with_help("wrap the inner array in a struct"),
                    );
                }
                if *len == 0 {
                    return Err(
                        Diagnostic::new("an array needs at least one element", *len_span)
                            .with_help("the size must be 1 or more"),
                    );
                }
                Ok(Some(self.array_of(elem_ty, *len)))
            }
            Type::Ptr(pointee) => Ok(self.lookup(pointee)?.map(|pointee| self.ptr_to(pointee))),
            Type::Struct { name, span } => match self.struct_ids.get(name) {
                Some(&id) => Ok(Some(Ty::Struct(id))),
                None => Err(Diagnostic::new(format!("unknown type '{}'", name), *span)
                    .with_help(format!("declare it first with 'struct {} {{ ... }}'", name))),
            },
        }
    }

    pub fn name(&self, ty: Ty) -> String {
        match ty {
            Ty::Struct(id) => self.structs[id].name.clone(),
            Ty::Ptr(id) => format!("{}*", self.name(self.ptrs[id])),
            Ty::Array(id) => {
                let (elem, len) = self.arrays[id];
                format!("{}[{}]", self.name(elem), len)
            }
            ty => ty.as_str().to_string(),
        }
    }

    pub fn size_of(&self, ty: Ty) -> Option<u64> {
        self.size_visiting(ty, &mut Vec::new())
    }

    pub fn field(&self, struct_id: usize, name: &str) -> Option<FieldLayout> {
        let mut offset = 0u64;
        for field in &self.structs[struct_id].fields {
            let ty = field.ty?;
            if field.name == name {
                return Some(FieldLayout { offset, ty });
            }
            offset = offset.saturating_add(self.size_of(ty)?);
        }
        None
    }

    fn size_visiting(&self, ty: Ty, visiting: &mut Vec<usize>) -> Option<u64> {
        match ty {
            Ty::Uint8 | Ty::Bool => Some(1),
            Ty::Uint16 => Some(2),
            Ty::Ptr(_) => Some(POINTER_SIZE),
            Ty::Array(id) => {
                let (elem, len) = self.arrays[id];
                let elem_size = self.size_visiting(elem, visiting)?;
                Some(elem_size.saturating_mul(len as u64))
            }
            Ty::Struct(id) => {
                if visiting.contains(&id) {
                    return None;
                }
                visiting.push(id);
                let mut total = 0u64;
                for field in &self.structs[id].fields {
                    total = total.saturating_add(self.size_visiting(field.ty?, visiting)?);
                }
                visiting.pop();
                Some(total)
            }
            Ty::Lit(_) => None,
        }
    }

    pub fn resolve(&self, ty: &Type) -> Option<Ty> {
        match ty {
            Type::Void => None,
            Type::Uint8 => Some(Ty::Uint8),
            Type::Uint16 => Some(Ty::Uint16),
            Type::Bool => Some(Ty::Bool),
            Type::Array { elem, len, .. } => self.find_array(self.resolve(elem)?, *len),
            Type::Ptr(pointee) => self.find_ptr(self.resolve(pointee)?),
            Type::Struct { name, .. } => self.struct_ids.get(name).map(|&id| Ty::Struct(id)),
        }
    }

    fn find_array(&self, elem: Ty, len: u16) -> Option<Ty> {
        let id = self.arrays.iter().position(|array| *array == (elem, len))?;
        Some(Ty::Array(id))
    }

    pub fn find_ptr(&self, pointee: Ty) -> Option<Ty> {
        let id = self.ptrs.iter().position(|ptr| *ptr == pointee)?;
        Some(Ty::Ptr(id))
    }

    fn array_of(&mut self, elem: Ty, len: u16) -> Ty {
        if let Some(ty) = self.find_array(elem, len) {
            return ty;
        }
        self.arrays.push((elem, len));
        Ty::Array(self.arrays.len() - 1)
    }

    pub fn ptr_to(&mut self, pointee: Ty) -> Ty {
        if let Some(ty) = self.find_ptr(pointee) {
            return ty;
        }
        self.ptrs.push(pointee);
        Ty::Ptr(self.ptrs.len() - 1)
    }
}

impl Checker {
    pub(super) fn resolve_type(&mut self, ty: &Type) -> Option<Ty> {
        match self.types.lookup(ty) {
            Ok(ty) => ty,
            Err(diagnostic) => {
                self.diagnostics.push(diagnostic);
                None
            }
        }
    }

    pub(super) fn known_type(&mut self, ty: &Type) -> Option<Ty> {
        self.types.lookup(ty).ok().flatten()
    }

    pub(super) fn ty_name(&self, ty: Ty) -> String {
        self.types.name(ty)
    }

    pub(super) fn ptr_to(&mut self, pointee: Ty) -> Ty {
        self.types.ptr_to(pointee)
    }
}
