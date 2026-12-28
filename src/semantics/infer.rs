use std::collections::HashMap;

use crate::ast::expr::Expr;
use crate::ast::ops::{BinaryOp, UnaryOp};
use crate::ast::{Function, Type};
use crate::semantics::info::Analysis;
use crate::semantics::ty::Ty;

pub struct Infer<'a> {
    analysis: &'a Analysis,
    scopes: Vec<HashMap<String, Ty>>,
}

pub fn concrete(ty: Ty, hint: Option<Ty>) -> Ty {
    match (ty, hint) {
        (Ty::Lit(_), Some(hint @ (Ty::Uint8 | Ty::Uint16))) => hint,
        (Ty::Lit(_), _) => Ty::Uint16,
        (ty, _) => ty,
    }
}

impl<'a> Infer<'a> {
    pub fn new(analysis: &'a Analysis) -> Self {
        let globals = analysis
            .statics
            .iter()
            .map(|item| (item.name.clone(), item.ty))
            .collect();
        Infer {
            analysis,
            scopes: vec![globals],
        }
    }

    pub fn array(&self, ty: Ty) -> Option<(Ty, u16)> {
        match ty {
            Ty::Array(id) => Some(self.analysis.types.arrays[id]),
            _ => None,
        }
    }

    pub fn pointed_size(&self, ty: Ty) -> Option<u16> {
        match ty {
            Ty::Ptr(id) => Some(self.size_of(self.analysis.types.ptrs[id])),
            _ => None,
        }
    }

    pub fn size_of(&self, ty: Ty) -> u16 {
        let size = self.analysis.types.size_of(ty);
        size.map_or(u16::MAX, |size| size.min(u16::MAX as u64) as u16)
    }

    pub fn field(&self, ty: Ty, name: &str) -> Option<(u16, Ty, usize)> {
        let Ty::Struct(id) = ty else {
            return None;
        };
        let field = self.analysis.types.field(id, name)?;
        Some((field.offset as u16, field.ty, id))
    }

    pub fn takes_this(&self, id: usize) -> bool {
        self.analysis.functions[id].takes_this
    }

    pub fn method(&self, ty: Ty, name: &str) -> Option<usize> {
        let Ty::Struct(id) = ty else {
            return None;
        };
        self.analysis
            .method_ids
            .get(&(id, name.to_string()))
            .copied()
    }

    pub fn associated(&self, owner: &str, name: &str) -> Option<usize> {
        let id = self.analysis.types.struct_ids.get(owner)?;
        self.method(Ty::Struct(*id), name)
    }

    pub fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    pub fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    pub fn declare(&mut self, name: &str, ty: Ty) {
        self.scopes
            .last_mut()
            .expect("scope stack is never empty")
            .insert(name.to_string(), ty);
    }

    pub fn enter_function(&mut self, id: usize, function: &Function) {
        let analysis = self.analysis;
        let info = &analysis.functions[id];
        self.push_scope();
        if let (Some(owner), true) = (info.owner, info.takes_this) {
            let this = analysis
                .types
                .find_ptr(Ty::Struct(owner))
                .expect("a method with 'this' has a pointer type to its struct");
            self.declare("this", this);
        }
        for (param, ty) in function.params.iter().zip(&info.params) {
            self.declare(&param.name, *ty);
        }
    }

    pub fn resolve(&self, ty: &Type) -> Ty {
        self.analysis
            .types
            .resolve(ty)
            .expect("a checked program only has valid value types")
    }

    pub fn infer_expecting(&self, expr: &Expr, expected: Ty) -> Ty {
        match expr {
            Expr::ArrayLit { .. } | Expr::ArrayRepeat { .. } => expected,
            _ => self.infer(expr),
        }
    }

    pub fn infer(&self, expr: &Expr) -> Ty {
        match expr {
            Expr::Int { value, .. } => Ty::Lit(Some(*value)),
            Expr::Bool { .. } => Ty::Bool,
            Expr::Var { name, .. } => self.variable(name),
            Expr::Cast { ty, .. } => self.resolve(ty),
            Expr::Unary { op, operand, .. } => self.unary(*op, operand),
            Expr::Binary { op, lhs, rhs } => binary(*op, self.infer(lhs), self.infer(rhs)),
            Expr::Call { name, .. } => self.return_type(self.analysis.function_ids[name]),
            Expr::Field { base, name, .. } => {
                let Ty::Struct(id) = self.infer(base) else {
                    panic!("a field access needs a struct");
                };
                self.analysis
                    .types
                    .field(id, name)
                    .expect("a checked program only uses existing fields")
                    .ty
            }
            Expr::Sizeof { ty, .. } => {
                let size = self
                    .analysis
                    .types
                    .size_of(self.resolve(ty))
                    .expect("a checked sizeof has a known size");
                Ty::Lit(Some(size as u16))
            }
            Expr::ArrayLit { .. } | Expr::ArrayRepeat { .. } => {
                panic!("an array literal needs an expected type")
            }
            Expr::Index { base, .. } => match self.infer(base) {
                Ty::Array(id) => self.analysis.types.arrays[id].0,
                ty => self.pointee(ty),
            },
            Expr::MethodCall { receiver, name, .. } => {
                let Ty::Struct(id) = self.infer(receiver) else {
                    panic!("a method call needs a struct");
                };
                self.return_type(self.analysis.method_ids[&(id, name.clone())])
            }
            Expr::StaticCall { owner, name, .. } => {
                let id = self.analysis.types.struct_ids[owner];
                self.return_type(self.analysis.method_ids[&(id, name.clone())])
            }
            Expr::Struct { name, .. } => Ty::Struct(self.analysis.types.struct_ids[name]),
        }
    }

    fn variable(&self, name: &str) -> Ty {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name))
            .copied()
            .expect("a checked program only uses declared variables")
    }

    fn return_type(&self, id: usize) -> Ty {
        self.analysis.functions[id]
            .return_type
            .expect("a void call has no value")
    }

    fn pointee(&self, ty: Ty) -> Ty {
        let Ty::Ptr(id) = ty else {
            panic!("only pointers have a pointee");
        };
        self.analysis.types.ptrs[id]
    }

    fn unary(&self, op: UnaryOp, operand: &Expr) -> Ty {
        match op {
            UnaryOp::Not => Ty::Bool,
            UnaryOp::BitNot => match self.infer(operand) {
                Ty::Lit(_) => Ty::Lit(None),
                ty => ty,
            },
            UnaryOp::AddrOf => self
                .analysis
                .types
                .find_ptr(self.infer(operand))
                .expect("a checked address-of has a pointer type"),
            UnaryOp::Deref => self.pointee(self.infer(operand)),
        }
    }
}

fn binary(op: BinaryOp, left: Ty, right: Ty) -> Ty {
    match op {
        BinaryOp::Lt
        | BinaryOp::Le
        | BinaryOp::Gt
        | BinaryOp::Ge
        | BinaryOp::Eq
        | BinaryOp::Ne
        | BinaryOp::And
        | BinaryOp::Or => Ty::Bool,
        BinaryOp::Add | BinaryOp::Sub if left.is_ptr() => left,
        BinaryOp::Add if right.is_ptr() => right,
        BinaryOp::Shl | BinaryOp::Shr => match left {
            Ty::Lit(_) => Ty::Lit(None),
            ty => ty,
        },
        _ => match (left, right) {
            (Ty::Lit(_), Ty::Lit(_)) => Ty::Lit(None),
            (Ty::Lit(_), ty) | (ty, Ty::Lit(_)) => ty,
            (ty, _) => ty,
        },
    }
}
