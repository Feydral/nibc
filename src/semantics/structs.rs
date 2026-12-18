use std::collections::HashSet;

use crate::ast::Struct;
use crate::semantics::Checker;
use crate::source::diagnostics::Diagnostic;

impl Checker {
    pub(super) fn structs(&mut self, structs: &[Struct]) {
        let mut names = HashSet::new();
        for item in structs {
            if !names.insert(item.name.as_str()) {
                self.diagnostics.push(
                    Diagnostic::new(
                        format!("struct '{}' is already defined", item.name),
                        item.name_span,
                    )
                    .with_help("use a different name"),
                );
                continue;
            }
            self.fields(item);
        }
    }

    fn fields(&mut self, item: &Struct) {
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
        }
    }
}
