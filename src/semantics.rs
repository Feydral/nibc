mod arrays;
mod expr;
pub mod flow;
mod labels;
mod methods;
mod sizeof;
mod stmt;
mod structs;
mod ty;

use std::collections::{HashMap, HashSet};

use crate::ast::{Function, Program, Type};
use crate::semantics::structs::StructInfo;
use crate::semantics::ty::Ty;
use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;

#[derive(Clone)]
struct Signature {
    params: Vec<Option<Ty>>,
    return_type: Option<Ty>,
    returns_void: bool,
    takes_this: bool,
}

struct Checker {
    scopes: Vec<HashMap<String, Option<Ty>>>,
    structs: Vec<StructInfo>,
    struct_ids: HashMap<String, usize>,
    ptrs: Vec<Ty>,
    arrays: Vec<(Ty, u16)>,
    signatures: HashMap<String, Signature>,
    methods: HashMap<(usize, String), Signature>,
    labels: HashSet<String>,
    return_type: Option<Ty>,
    returns_void: bool,
    diagnostics: Vec<Diagnostic>,
}

pub fn check(program: &Program) -> Vec<Diagnostic> {
    let mut checker = Checker {
        scopes: Vec::new(),
        structs: Vec::new(),
        struct_ids: HashMap::new(),
        ptrs: Vec::new(),
        arrays: Vec::new(),
        signatures: HashMap::new(),
        methods: HashMap::new(),
        labels: HashSet::new(),
        return_type: None,
        returns_void: true,
        diagnostics: Vec::new(),
    };
    checker.structs(&program.structs);
    checker.scopes.push(HashMap::new());
    for item in &program.statics {
        let ty = checker.resolve_type(&item.ty);
        checker.declare("static", &item.name, ty, item.name_span);
    }
    for function in &program.functions {
        let signature = Signature {
            params: function
                .params
                .iter()
                .map(|param| checker.resolve_type(&param.ty))
                .collect(),
            return_type: checker.resolve_type(&function.return_type),
            returns_void: function.return_type == Type::Void,
            takes_this: function.this_span.is_some(),
        };
        if let Some(owner) = &function.owner {
            checker.register_method(owner, function, signature);
            continue;
        }
        if function.name == "main" {
            checker.entry_point(function);
        }
        if checker.signatures.contains_key(&function.name) {
            checker.diagnostics.push(
                Diagnostic::new(
                    format!("function '{}' is already defined", function.name),
                    function.name_span,
                )
                .with_help("use a different name"),
            );
            continue;
        }
        checker.signatures.insert(function.name.clone(), signature);
    }
    for function in &program.functions {
        checker.function(function);
    }
    checker.diagnostics
}

impl Checker {
    fn entry_point(&mut self, function: &Function) {
        if function.return_type != Type::Void {
            self.diagnostics.push(
                Diagnostic::new("'main' must return 'void'", function.name_span)
                    .with_help("write it like this: void main() { ... }"),
            );
        }
        if let Some(param) = function.params.first() {
            self.diagnostics.push(
                Diagnostic::new("'main' cannot have parameters", param.span)
                    .with_help("write it like this: void main() { ... }"),
            );
        }
    }

    fn function(&mut self, function: &Function) {
        self.return_type = self.known_type(&function.return_type);
        self.returns_void = function.return_type == Type::Void;
        self.start_labels(&function.body);
        self.scopes.push(HashMap::new());
        if let Some(span) = function.this_span {
            let ty = self.this_type(function);
            self.declare("parameter", "this", ty, span);
        }
        for param in &function.params {
            let ty = self.known_type(&param.ty);
            self.declare("parameter", &param.name, ty, param.name_span);
        }
        for stmt in &function.body.statements {
            self.stmt(stmt);
        }
        self.scopes.pop();
        if function.return_type != Type::Void && flow::falls_through(&function.body) {
            let end = function.body.span.end;
            self.diagnostics.push(
                Diagnostic::new(
                    format!(
                        "function '{}' can reach its end without returning a value",
                        function.name
                    ),
                    Span::new(end - 1, end),
                )
                .with_help("make sure every path ends with 'return <value>;'"),
            );
        }
    }

    fn declare(&mut self, kind: &str, name: &str, ty: Option<Ty>, span: Span) {
        let scope = self.scopes.last_mut().expect("scope stack is never empty");
        if scope.contains_key(name) {
            self.diagnostics.push(
                Diagnostic::new(
                    format!("{} '{}' is already declared in this scope", kind, name),
                    span,
                )
                .with_help("use a different name"),
            );
        } else {
            scope.insert(name.to_string(), ty);
        }
    }
}
