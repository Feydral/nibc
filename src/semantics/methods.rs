use crate::ast::expr::Expr;
use crate::ast::{Function, Owner, Type};
use crate::semantics::ty::Ty;
use crate::semantics::{Checker, Signature};
use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;

impl Checker {
    pub(super) fn register_method(
        &mut self,
        owner: &Owner,
        function: &Function,
        signature: Signature,
    ) {
        let owner_ty = self.resolve_type(&Type::Struct {
            name: owner.name.clone(),
            span: owner.span,
        });
        let Some(Ty::Struct(id)) = owner_ty else {
            return;
        };
        let key = (id, function.name.clone());
        if self.methods.contains_key(&key) {
            self.diagnostics.push(
                Diagnostic::new(
                    format!(
                        "method '{}::{}' is already defined",
                        owner.name, function.name
                    ),
                    function.name_span,
                )
                .with_help("use a different name"),
            );
            return;
        }
        self.methods.insert(key, signature);
    }

    pub(super) fn static_call(
        &mut self,
        owner: &str,
        owner_span: Span,
        name: &str,
        name_span: Span,
        args: &[Expr],
        span: Span,
        as_value: bool,
    ) -> Option<Ty> {
        let arg_types: Vec<Option<Ty>> = args.iter().map(|arg| self.expr(arg)).collect();
        let owner_ty = self.resolve_type(&Type::Struct {
            name: owner.to_string(),
            span: owner_span,
        });
        let Some(Ty::Struct(id)) = owner_ty else {
            return None;
        };
        let signature = self.method(id, name, name_span)?;
        let label = format!("{}::{}", owner, name);
        self.finish_call(&label, signature, args, arg_types, span, as_value)
    }

    fn method(&mut self, id: usize, name: &str, name_span: Span) -> Option<Signature> {
        if let Some(signature) = self.methods.get(&(id, name.to_string())) {
            return Some(signature.clone());
        }
        let owner = &self.structs[id].name;
        let mut names: Vec<&str> = self
            .methods
            .keys()
            .filter(|(owner_id, _)| *owner_id == id)
            .map(|(_, method)| method.as_str())
            .collect();
        names.sort();
        let help = if names.is_empty() {
            format!(
                "declare it with '<type> {}::{}(...) {{ ... }}'",
                owner, name
            )
        } else {
            format!("available methods: {}", names.join(", "))
        };
        let message = format!("struct '{}' has no method '{}'", owner, name);
        self.diagnostics
            .push(Diagnostic::new(message, name_span).with_help(help));
        None
    }
}
