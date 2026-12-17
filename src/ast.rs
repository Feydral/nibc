mod expr;
mod ops;
mod stmt;

pub use expr::Expr;
pub use ops::{AssignOp, BinaryOp, UnaryOp};
pub use stmt::{
    Assign, DoWhileStmt, ElseBranch, ForInit, ForStmt, GotoStmt, IfStmt, Label, LoopStmt,
    ReturnStmt, Stmt, VarDecl, WhileStmt,
};

use crate::source::span::Span;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub functions: Vec<Function>,
    pub main: Block,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Type {
    Void,
    Uint8,
    Uint16,
    Bool,
}

impl Type {
    pub fn name(self) -> &'static str {
        match self {
            Type::Void => "void",
            Type::Uint8 => "uint8",
            Type::Uint16 => "uint16",
            Type::Bool => "bool",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Function {
    pub return_type: Type,
    pub name: String,
    pub name_span: Span,
    pub params: Vec<Param>,
    pub body: Block,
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
