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

    pub(super) fn this_type(&mut self, function: &Function) -> Option<Ty> {
        let owner = function.owner.as_ref()?;
        let id = *self.types.struct_ids.get(&owner.name)?;
        Some(self.ptr_to(Ty::Struct(id)))
    }

    pub(super) fn method_call(
        &mut self,
        receiver: &Expr,
        name: &str,
        name_span: Span,
        args: &[Expr],
        span: Span,
        as_value: bool,
    ) -> Option<Ty> {
        let (receiver_ty, lvalue) = self.expr_place(receiver);
        let Some(receiver_ty) = receiver_ty else {
            self.eval_args(args, None);
            return None;
        };
        let Ty::Struct(id) = receiver_ty else {
            let message = format!(
                "cannot call method '{}' on '{}'",
                name,
                self.ty_name(receiver_ty)
            );
            let help = self.not_a_struct_help(receiver_ty, "methods");
            self.diagnostics
                .push(Diagnostic::new(message, receiver.span()).with_help(help));
            self.eval_args(args, None);
            return None;
        };
        let Some(signature) = self.method(id, name, name_span) else {
            self.eval_args(args, None);
            return None;
        };
        let label = format!("{}::{}", self.types.structs[id].name, name);
        if !signature.takes_this {
            self.diagnostics.push(
                Diagnostic::new(
                    format!("method '{}' does not take 'this'", label),
                    name_span,
                )
                .with_help(format!("call it as '{}(...)'", label)),
            );
            self.eval_args(args, None);
            return None;
        }
        if !lvalue {
            self.diagnostics.push(
                Diagnostic::new(
                    format!("cannot call method '{}' on a temporary value", name),
                    receiver.span(),
                )
                .with_help("store the value in a variable first"),
            );
        }
        let arg_types = self.eval_args(args, Some(&signature.params));
        self.finish_call(&label, signature, args, arg_types, span, as_value)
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
        let owner_ty = self.resolve_type(&Type::Struct {
            name: owner.to_string(),
            span: owner_span,
        });
        let Some(Ty::Struct(id)) = owner_ty else {
            self.eval_args(args, None);
            return None;
        };
        let Some(signature) = self.method(id, name, name_span) else {
            self.eval_args(args, None);
            return None;
        };
        let label = format!("{}::{}", owner, name);
        if signature.takes_this {
            self.diagnostics.push(
                Diagnostic::new(
                    format!("method '{}' needs a value to work on", label),
                    name_span,
                )
                .with_help(format!(
                    "call it on a value, for example 'value.{}(...)'",
                    name
                )),
            );
            self.eval_args(args, None);
            return None;
        }
        let arg_types = self.eval_args(args, Some(&signature.params));
        self.finish_call(&label, signature, args, arg_types, span, as_value)
    }

    fn method(&mut self, id: usize, name: &str, name_span: Span) -> Option<Signature> {
        if let Some(signature) = self.methods.get(&(id, name.to_string())) {
            return Some(signature.clone());
        }
        let owner = &self.types.structs[id].name;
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
