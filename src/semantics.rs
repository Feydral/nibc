mod expr;
pub mod flow;
mod labels;
mod stmt;
mod structs;
mod ty;

use std::collections::{HashMap, HashSet};

use crate::ast::{Function, Program, Type};
use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;

struct Signature {
    params: Vec<Type>,
    return_type: Type,
}

struct Checker {
    scopes: Vec<HashMap<String, Type>>,
    signatures: HashMap<String, Signature>,
    labels: HashSet<String>,
    return_type: Type,
    diagnostics: Vec<Diagnostic>,
}

pub fn check(program: &Program) -> Vec<Diagnostic> {
    let mut checker = Checker {
        scopes: Vec::new(),
        signatures: HashMap::new(),
        labels: HashSet::new(),
        return_type: Type::Void,
        diagnostics: Vec::new(),
    };
    checker.structs(&program.structs);
    checker.scopes.push(HashMap::new());
    for item in &program.statics {
        checker.declare("static", &item.name, item.ty, item.name_span);
    }
    for function in &program.functions {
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
        checker.signatures.insert(
            function.name.clone(),
            Signature {
                params: function.params.iter().map(|param| param.ty).collect(),
                return_type: function.return_type,
            },
        );
    }
    for function in &program.functions {
        checker.function(function);
    }
    checker.return_type = Type::Void;
    checker.start_labels(&program.main);
    checker.block(&program.main);
    checker.diagnostics
}

impl Checker {
    fn function(&mut self, function: &Function) {
        self.return_type = function.return_type;
        self.start_labels(&function.body);
        self.scopes.push(HashMap::new());
        for param in &function.params {
            self.declare("parameter", &param.name, param.ty, param.name_span);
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

    fn declare(&mut self, kind: &str, name: &str, ty: Type, span: Span) {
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
