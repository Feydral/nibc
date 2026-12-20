use std::collections::HashSet;

use crate::ast::expr::FieldInit;
use crate::ast::{Struct, Type};
use crate::semantics::Checker;
use crate::semantics::ty::Ty;
use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;

pub(super) struct StructInfo {
    pub(super) name: String,
    pub(super) fields: Vec<FieldInfo>,
}

pub(super) struct FieldInfo {
    pub(super) name: String,
    pub(super) ty: Option<Ty>,
}

impl Checker {
    pub(super) fn structs(&mut self, structs: &[Struct]) {
        self.register_structs(structs);
        for (id, item) in structs.iter().enumerate() {
            if self.is_registered(id, item) {
                self.fields(id, item);
            }
        }
        for (id, item) in structs.iter().enumerate() {
            if self.is_registered(id, item)
                && self.contains(id, id, &mut vec![false; structs.len()])
            {
                self.diagnostics.push(
                    Diagnostic::new(
                        format!("struct '{}' contains itself", item.name),
                        item.name_span,
                    )
                    .with_help("a struct cannot contain itself, not even through other structs"),
                );
            }
        }
    }

    fn register_structs(&mut self, structs: &[Struct]) {
        for (id, item) in structs.iter().enumerate() {
            if self.struct_ids.contains_key(&item.name) {
                self.diagnostics.push(
                    Diagnostic::new(
                        format!("struct '{}' is already defined", item.name),
                        item.name_span,
                    )
                    .with_help("use a different name"),
                );
            } else {
                self.struct_ids.insert(item.name.clone(), id);
            }
            self.structs.push(StructInfo {
                name: item.name.clone(),
                fields: Vec::new(),
            });
        }
    }

    fn is_registered(&self, id: usize, item: &Struct) -> bool {
        self.struct_ids.get(&item.name) == Some(&id)
    }

    fn fields(&mut self, id: usize, item: &Struct) {
        if item.fields.is_empty() {
            self.diagnostics.push(
                Diagnostic::new(
                    format!("struct '{}' has no fields", item.name),
                    item.name_span,
                )
                .with_help("add at least one field, for example 'uint8 x,'"),
            );
        }
        let mut names = HashSet::new();
        let mut types = Vec::new();
        for field in &item.fields {
            if !names.insert(field.name.as_str()) {
                self.diagnostics.push(
                    Diagnostic::new(
                        format!(
                            "field '{}' is already declared in struct '{}'",
                            field.name, item.name
                        ),
                        field.name_span,
                    )
                    .with_help("use a different name"),
                );
            }
            types.push(FieldInfo {
                name: field.name.clone(),
                ty: self.resolve_type(&field.ty),
            });
        }
        self.structs[id].fields = types;
    }

    fn inner_struct(&self, ty: Option<Ty>) -> Option<usize> {
        match ty? {
            Ty::Struct(id) => Some(id),
            Ty::Array(id) => self.inner_struct(Some(self.arrays[id].0)),
            _ => None,
        }
    }

    fn contains(&self, from: usize, target: usize, seen: &mut Vec<bool>) -> bool {
        for field in &self.structs[from].fields {
            let Some(next) = self.inner_struct(field.ty) else {
                continue;
            };
            if next == target {
                return true;
            }
            if !seen[next] {
                seen[next] = true;
                if self.contains(next, target, seen) {
                    return true;
                }
            }
        }
        false
    }

    pub(super) fn field_type(
        &mut self,
        base: Option<Ty>,
        name: &str,
        name_span: Span,
        span: Span,
    ) -> Option<Ty> {
        let base = base?;
        let Ty::Struct(id) = base else {
            let message = format!("cannot access field '{}' on '{}'", name, self.ty_name(base));
            let help = self.not_a_struct_help(base, "fields");
            self.diagnostics
                .push(Diagnostic::new(message, span).with_help(help));
            return None;
        };
        self.lookup_field(id, name, name_span)
    }

    pub(super) fn not_a_struct_help(&self, ty: Ty, noun: &str) -> String {
        match ty {
            Ty::Ptr(id) if self.ptrs[id].is_struct() => {
                "use '->' instead of '.' on a pointer".to_string()
            }
            _ => format!("only structs have {}", noun),
        }
    }

    fn lookup_field(&mut self, id: usize, name: &str, name_span: Span) -> Option<Ty> {
        let info = &self.structs[id];
        if let Some(field) = info.fields.iter().find(|field| field.name == name) {
            return field.ty;
        }
        let message = format!("struct '{}' has no field '{}'", info.name, name);
        let names: Vec<&str> = info
            .fields
            .iter()
            .map(|field| field.name.as_str())
            .collect();
        let help = format!("available fields: {}", names.join(", "));
        self.diagnostics
            .push(Diagnostic::new(message, name_span).with_help(help));
        None
    }

    pub(super) fn struct_literal(
        &mut self,
        name: &str,
        name_span: Span,
        fields: &[FieldInit],
        span: Span,
    ) -> Option<Ty> {
        let ty = self.resolve_type(&Type::Struct {
            name: name.to_string(),
            span: name_span,
        });
        let Some(Ty::Struct(id)) = ty else {
            for init in fields {
                self.expr_expecting(&init.value, None);
            }
            return None;
        };
        let mut seen = HashSet::new();
        for init in fields {
            if !seen.insert(init.name.as_str()) {
                self.diagnostics.push(
                    Diagnostic::new(
                        format!("field '{}' is initialized twice", init.name),
                        init.name_span,
                    )
                    .with_help("remove one of them"),
                );
                self.expr_expecting(&init.value, None);
                continue;
            }
            let field_ty = self.lookup_field(id, &init.name, init.name_span);
            let value_ty = self.expr_expecting(&init.value, field_ty);
            if let Some(expected) = field_ty {
                self.expect_type(expected, value_ty, &init.value);
            }
        }
        let missing: Vec<&str> = self.structs[id]
            .fields
            .iter()
            .map(|field| field.name.as_str())
            .filter(|field| !seen.contains(field))
            .collect();
        if !missing.is_empty() {
            let message = format!(
                "missing {} in '{}' literal: {}",
                if missing.len() == 1 {
                    "field"
                } else {
                    "fields"
                },
                name,
                missing.join(", ")
            );
            let help = format!(
                "every field needs a value, for example '{}: <value>'",
                missing[0]
            );
            self.diagnostics
                .push(Diagnostic::new(message, span).with_help(help));
        }
        ty
    }
}
