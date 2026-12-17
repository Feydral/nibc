use super::{BinaryOp, Type, UnaryOp};
use crate::source::span::Span;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expr {
    Int {
        value: u16,
        span: Span,
    },
    Bool {
        value: bool,
        span: Span,
    },
    Var {
        name: String,
        span: Span,
    },
    Cast {
        operand: Box<Expr>,
        ty: Type,
        span: Span,
    },
    Unary {
        op: UnaryOp,
        operand: Box<Expr>,
        span: Span,
    },
    Binary {
        op: BinaryOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    Call {
        name: String,
        name_span: Span,
        args: Vec<Expr>,
        span: Span,
    },
}

impl Expr {
    pub fn span(&self) -> Span {
        match self {
            Expr::Int { span, .. }
            | Expr::Bool { span, .. }
            | Expr::Var { span, .. }
            | Expr::Unary { span, .. }
            | Expr::Cast { span, .. }
            | Expr::Call { span, .. } => *span,
            Expr::Binary { lhs, rhs, .. } => Span {
                start: lhs.span().start,
                end: rhs.span().end,
            },
        }
    }
}
