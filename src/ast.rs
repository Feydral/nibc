pub mod expr;
pub mod ops;
pub mod stmt;

use crate::ast::stmt::Stmt;
use crate::source::span::Span;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub structs: Vec<Struct>,
    pub statics: Vec<Static>,
    pub functions: Vec<Function>,
    pub main: Block,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Type {
    Void,
    Uint8,
    Uint16,
    Bool,
    Struct {
        name: String,
        span: Span,
    },
    Ptr(Box<Type>),
    Array {
        elem: Box<Type>,
        len: u16,
        len_span: Span,
    },
}

impl Type {
    pub fn as_str(&self) -> &str {
        match self {
            Type::Void => "void",
            Type::Uint8 => "uint8",
            Type::Uint16 => "uint16",
            Type::Bool => "bool",
            Type::Struct { name, .. } => name,
            Type::Ptr(_) => "pointer",
            Type::Array { .. } => "array",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Struct {
    pub name: String,
    pub name_span: Span,
    pub fields: Vec<Field>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub ty: Type,
    pub name: String,
    pub name_span: Span,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Static {
    pub ty: Type,
    pub name: String,
    pub name_span: Span,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Function {
    pub return_type: Type,
    pub owner: Option<Owner>,
    pub name: String,
    pub name_span: Span,
    pub this_span: Option<Span>,
    pub params: Vec<Param>,
    pub body: Block,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    pub name: String,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Param {
    pub ty: Type,
    pub name: String,
    pub name_span: Span,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub statements: Vec<Stmt>,
    pub span: Span,
}
