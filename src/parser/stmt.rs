use super::Parser;
use crate::ast::{Assign, AssignOp, Block, Expr, GotoStmt, Label, ReturnStmt, Stmt, VarDecl};
use crate::lexer::keyword::Keyword;
use crate::lexer::token::TokenKind;
use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;

impl<'a> Parser<'a> {
    pub(super) fn parse_block(&mut self) -> Result<Block, Diagnostic> {
        let open = self
            .expect(TokenKind::LBrace, "'{'")
            .map_err(|d| d.with_help("a block in curly braces is required here"))?;
        let mut statements = Vec::new();
        loop {
            match self.peek().kind {
                TokenKind::RBrace => break,
                TokenKind::Eof => return Err(self.unexpected("'}'")),
                _ => statements.push(self.parse_stmt()?),
            }
        }
        let close = self.expect(TokenKind::RBrace, "'}'")?;
        Ok(Block {
            statements,
            span: Span {
                start: open.span.start,
                end: close.span.end,
            },
        })
    }

    fn parse_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        match self.peek().kind {
            TokenKind::Keyword(Keyword::Uint8 | Keyword::Uint16 | Keyword::Bool) => {
                Ok(Stmt::VarDecl(self.parse_var_decl()?))
            }
            TokenKind::Keyword(Keyword::If) => Ok(Stmt::If(self.parse_if()?)),
            TokenKind::Keyword(Keyword::While) => Ok(Stmt::While(self.parse_while()?)),
            TokenKind::Keyword(Keyword::Do) => Ok(Stmt::DoWhile(self.parse_do_while()?)),
            TokenKind::Keyword(Keyword::For) => Ok(Stmt::For(self.parse_for()?)),
            TokenKind::Keyword(Keyword::Loop) => Ok(Stmt::Loop(self.parse_loop()?)),
            TokenKind::LBrace => Ok(Stmt::Block(self.parse_block()?)),
            TokenKind::Keyword(Keyword::Break) => self.parse_jump("break", Stmt::Break),
            TokenKind::Keyword(Keyword::Continue) => self.parse_jump("continue", Stmt::Continue),
            TokenKind::Keyword(Keyword::Return) => Ok(Stmt::Return(self.parse_return()?)),
            TokenKind::Keyword(Keyword::Goto) => Ok(Stmt::Goto(self.parse_goto()?)),
            TokenKind::Tick => Ok(Stmt::Label(self.parse_label()?)),
            TokenKind::Ident if self.is_assign_start() => Ok(Stmt::Assign(self.parse_assign()?)),
            TokenKind::Ident
            | TokenKind::Int
            | TokenKind::LParen
            | TokenKind::Bang
            | TokenKind::Tilde
            | TokenKind::Keyword(Keyword::True | Keyword::False) => self.parse_expr_stmt(),
            _ => Err(self.unexpected("a statement")),
        }
    }

    pub(super) fn parse_var_decl(&mut self) -> Result<VarDecl, Diagnostic> {
        let start = self.peek();
        let ty = self.parse_type(false)?;
        let name = self.expect(TokenKind::Ident, "a variable name")?;
        self.expect(TokenKind::Eq, "'='")?;
        let init = self.parse_expr()?;
        let semi = self.expect(TokenKind::Semi, "';'")?;
        Ok(VarDecl {
            ty,
            name: self.text(name).to_string(),
            name_span: name.span,
            init,
            span: Span {
                start: start.span.start,
                end: semi.span.end,
            },
        })
    }

    fn is_assign_start(&self) -> bool {
        let next = self.tokens[self.pos + 1].kind;
        assign_op(next).is_some() || matches!(next, TokenKind::PlusPlus | TokenKind::MinusMinus)
    }

    fn parse_expr_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        let expr = self.parse_expr()?;
        self.expect(TokenKind::Semi, "';'")?;
        Ok(Stmt::Expr(expr))
    }

    pub(super) fn parse_assign(&mut self) -> Result<Assign, Diagnostic> {
        let mut assign = self.parse_assign_without_semi()?;
        let semi = self.expect(TokenKind::Semi, "';'")?;
        assign.span.end = semi.span.end;
        Ok(assign)
    }

    pub(super) fn parse_assign_without_semi(&mut self) -> Result<Assign, Diagnostic> {
        let name = self.advance();
        let op_token = self.peek();
        let (op, value, end) = if let Some(op) = assign_op(op_token.kind) {
            self.advance();
            let value = self.parse_expr()?;
            let end = value.span().end;
            (op, value, end)
        } else if matches!(op_token.kind, TokenKind::PlusPlus | TokenKind::MinusMinus) {
            self.advance();
            let op = if op_token.kind == TokenKind::PlusPlus {
                AssignOp::Add
            } else {
                AssignOp::Sub
            };
            let one = Expr::Int {
                value: 1,
                span: op_token.span,
            };
            (op, one, op_token.span.end)
        } else {
            return Err(self.unexpected("an assignment operator, '++' or '--'"));
        };
        Ok(Assign {
            name: self.text(name).to_string(),
            name_span: name.span,
            op,
            value,
            span: Span {
                start: name.span.start,
                end,
            },
        })
    }

    fn parse_label_name(&mut self) -> Result<(String, Span), Diagnostic> {
        let tick = self.expect(TokenKind::Tick, "a label like 'name")?;
        let name = self.expect(TokenKind::Ident, "a label name")?;
        let span = Span {
            start: tick.span.start,
            end: name.span.end,
        };
        if name.span.start != tick.span.end {
            return Err(Diagnostic::new(
                "a label name must directly follow the apostrophe",
                span,
            ));
        }
        Ok((self.text(name).to_string(), span))
    }

    fn parse_label(&mut self) -> Result<Label, Diagnostic> {
        let (name, span) = self.parse_label_name()?;
        Ok(Label { name, span })
    }

    fn parse_goto(&mut self) -> Result<GotoStmt, Diagnostic> {
        let start = self.advance();
        let (label, label_span) = self.parse_label_name()?;
        let semi = self.expect(TokenKind::Semi, "';'")?;
        Ok(GotoStmt {
            label,
            label_span,
            span: Span {
                start: start.span.start,
                end: semi.span.end,
            },
        })
    }

    fn parse_return(&mut self) -> Result<ReturnStmt, Diagnostic> {
        let start = self.advance();
        let value = if self.peek().kind == TokenKind::Semi {
            None
        } else {
            Some(self.parse_expr()?)
        };
        let semi = self.expect(TokenKind::Semi, "';'")?;
        Ok(ReturnStmt {
            value,
            span: Span {
                start: start.span.start,
                end: semi.span.end,
            },
        })
    }

    fn parse_jump(&mut self, keyword: &str, make: fn(Span) -> Stmt) -> Result<Stmt, Diagnostic> {
        let start = self.advance();
        if self.loop_depth == 0 {
            return Err(
                Diagnostic::new(format!("'{}' outside of a loop", keyword), start.span).with_help(
                    format!("'{}' can only be used inside 'while' or 'loop'", keyword),
                ),
            );
        }
        let semi = self.expect(TokenKind::Semi, "';'")?;
        Ok(make(Span {
            start: start.span.start,
            end: semi.span.end,
        }))
    }
}

fn assign_op(kind: TokenKind) -> Option<AssignOp> {
    let op = match kind {
        TokenKind::Eq => AssignOp::Set,
        TokenKind::PlusEq => AssignOp::Add,
        TokenKind::MinusEq => AssignOp::Sub,
        TokenKind::AmpEq => AssignOp::BitAnd,
        TokenKind::PipeEq => AssignOp::BitOr,
        TokenKind::CaretEq => AssignOp::BitXor,
        TokenKind::ShlEq => AssignOp::Shl,
        TokenKind::ShrEq => AssignOp::Shr,
        _ => return None,
    };
    Some(op)
}
