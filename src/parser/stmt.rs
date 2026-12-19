use crate::ast::Block;
use crate::ast::expr::Expr;
use crate::ast::ops::AssignOp;
use crate::ast::stmt::{Assign, GotoStmt, Label, Member, Place, ReturnStmt, Stmt, VarDecl};
use crate::lexer::keyword::Keyword;
use crate::lexer::token::TokenKind;
use crate::parser::Parser;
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
            span: open.span.to(close.span),
        })
    }

    fn parse_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        match self.peek().kind {
            _ if self.is_decl_start() => Ok(Stmt::VarDecl(self.parse_var_decl()?)),
            TokenKind::Keyword(Keyword::If) => Ok(Stmt::If(self.parse_if()?)),
            TokenKind::Keyword(Keyword::While) => Ok(Stmt::While(self.parse_while()?)),
            TokenKind::Keyword(Keyword::Do) => Ok(Stmt::DoWhile(self.parse_do_while()?)),
            TokenKind::Keyword(Keyword::For) => Ok(Stmt::For(self.parse_for()?)),
            TokenKind::Keyword(Keyword::Loop) => Ok(Stmt::Loop(self.parse_loop()?)),
            TokenKind::LBrace => Ok(Stmt::Block(self.parse_block()?)),
            TokenKind::Keyword(Keyword::Break) => self.parse_jump(Keyword::Break, Stmt::Break),
            TokenKind::Keyword(Keyword::Continue) => {
                self.parse_jump(Keyword::Continue, Stmt::Continue)
            }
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
            span: start.span.to(semi.span),
        })
    }

    fn is_assign_start(&self) -> bool {
        let mut pos = self.pos + 1;
        while self.tokens[pos].kind == TokenKind::Dot
            && self.tokens[pos + 1].kind == TokenKind::Ident
        {
            pos += 2;
        }
        let next = self.tokens[pos];
        AssignOp::from_text(self.text(next)).is_some()
            || matches!(next.kind, TokenKind::PlusPlus | TokenKind::MinusMinus)
    }

    fn parse_place(&mut self) -> Result<Place, Diagnostic> {
        let name = self.advance();
        let mut members = Vec::new();
        let mut span = name.span;
        while self.peek().kind == TokenKind::Dot {
            self.advance();
            let member = self.expect(TokenKind::Ident, "a field name")?;
            members.push(Member {
                name: self.text(member).to_string(),
                span: member.span,
            });
            span = name.span.to(member.span);
        }
        Ok(Place {
            name: self.text(name).to_string(),
            name_span: name.span,
            members,
            span,
        })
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
        let target = self.parse_place()?;
        let op_token = self.peek();
        let (op, value, end) = if let Some(op) = AssignOp::from_text(self.text(op_token)) {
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
            op,
            value,
            span: Span::new(target.span.start, end),
            target,
        })
    }

    fn parse_label_name(&mut self) -> Result<(String, Span), Diagnostic> {
        let tick = self.expect(TokenKind::Tick, "a label like 'name")?;
        let name = self.expect(TokenKind::Ident, "a label name")?;
        let span = tick.span.to(name.span);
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
            span: start.span.to(semi.span),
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
            span: start.span.to(semi.span),
        })
    }

    fn parse_jump(&mut self, keyword: Keyword, make: fn(Span) -> Stmt) -> Result<Stmt, Diagnostic> {
        let start = self.advance();
        if self.loop_depth == 0 {
            return Err(Diagnostic::new(
                format!("'{}' outside of a loop", keyword.as_str()),
                start.span,
            )
            .with_help(format!(
                "'{}' can only be used inside 'while', 'do', 'for' or 'loop'",
                keyword.as_str()
            )));
        }
        let semi = self.expect(TokenKind::Semi, "';'")?;
        Ok(make(start.span.to(semi.span)))
    }
}
