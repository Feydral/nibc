use std::collections::HashSet;

use crate::ast::Struct;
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

    fn contains(&self, from: usize, target: usize, seen: &mut Vec<bool>) -> bool {
        for field in &self.structs[from].fields {
            let Some(Ty::Struct(next)) = field.ty else {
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
            self.diagnostics
                .push(Diagnostic::new(message, span).with_help("only structs have fields"));
            return None;
        };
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
}
