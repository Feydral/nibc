use std::collections::HashMap;

use crate::ast::{Program, Type};
use crate::semantics::ty::{Ty, Types};

pub struct Analysis {
    pub types: Types,
    pub statics: Vec<StaticInfo>,
    pub functions: Vec<FunctionInfo>,
    pub function_ids: HashMap<String, usize>,
    pub method_ids: HashMap<(usize, String), usize>,
}

pub struct StaticInfo {
    pub name: String,
    pub ty: Ty,
}

pub struct FunctionInfo {
    pub name: String,
    pub owner: Option<usize>,
    pub takes_this: bool,
    pub params: Vec<Ty>,
    pub return_type: Option<Ty>,
}

pub(super) fn build(mut types: Types, program: &Program) -> Analysis {
    let statics = program
        .statics
        .iter()
        .map(|item| StaticInfo {
            name: item.name.clone(),
            ty: value_type(&mut types, &item.ty),
        })
        .collect();
    let mut functions = Vec::new();
    let mut function_ids = HashMap::new();
    let mut method_ids = HashMap::new();
    for (id, function) in program.functions.iter().enumerate() {
        let owner = function
            .owner
            .as_ref()
            .map(|owner| types.struct_ids[&owner.name]);
        match owner {
            Some(owner) => method_ids.insert((owner, function.name.clone()), id),
            None => function_ids.insert(function.name.clone(), id),
        };
        let params = function
            .params
            .iter()
            .map(|param| value_type(&mut types, &param.ty))
            .collect();
        functions.push(FunctionInfo {
            name: function.name.clone(),
            owner,
            takes_this: function.this_span.is_some(),
            params,
            return_type: types.lookup(&function.return_type).ok().flatten(),
        });
    }
    Analysis {
        types,
        statics,
        functions,
        function_ids,
        method_ids,
    }
}

fn value_type(types: &mut Types, ty: &Type) -> Ty {
    types
        .lookup(ty)
        .ok()
        .flatten()
        .expect("a checked program only has valid value types")
}
