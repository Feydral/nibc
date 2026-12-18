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
use crate::text_enum::text_enum;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub functions: Vec<Function>,
    pub main: Block,
}

text_enum! {
    pub enum Type {
        Void => "void",
        Uint8 => "uint8",
        Uint16 => "uint16",
        Bool => "bool",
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
