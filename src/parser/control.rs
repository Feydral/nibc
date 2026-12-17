use super::Parser;
use crate::ast::{
    Block, DoWhileStmt, ElseBranch, Expr, ForInit, ForStmt, IfStmt, LoopStmt, WhileStmt,
};
use crate::lexer::keyword::Keyword;
use crate::lexer::token::TokenKind;
use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;

impl<'a> Parser<'a> {
    fn parse_condition(&mut self, keyword: &str) -> Result<Expr, Diagnostic> {
        self.expect(TokenKind::LParen, "'('").map_err(|d| {
            d.with_help(format!(
                "the condition after '{}' must be in parentheses",
                keyword
            ))
        })?;
        let condition = self.parse_expr()?;
        self.expect(TokenKind::RParen, "')'")?;
        Ok(condition)
    }

    pub(super) fn parse_if(&mut self) -> Result<IfStmt, Diagnostic> {
        let start = self.advance();
        let condition = self.parse_condition("if")?;
        let then_block = self.parse_block()?;
        let mut end = then_block.span.end;

        let else_branch = if self.peek().kind == TokenKind::Keyword(Keyword::Else) {
            self.advance();
            if self.peek().kind == TokenKind::Keyword(Keyword::If) {
                let nested = self.parse_if()?;
                end = nested.span.end;
                Some(ElseBranch::If(Box::new(nested)))
            } else {
                let block = self.parse_block()?;
                end = block.span.end;
                Some(ElseBranch::Block(block))
            }
        } else {
            None
        };

        Ok(IfStmt {
            condition,
            then_block,
            else_branch,
            span: Span {
                start: start.span.start,
                end,
            },
        })
    }

    pub(super) fn parse_while(&mut self) -> Result<WhileStmt, Diagnostic> {
        let start = self.advance();
        let condition = self.parse_condition("while")?;
        let body = self.parse_loop_body()?;
        let end = body.span.end;
        Ok(WhileStmt {
            condition,
            body,
            span: Span {
                start: start.span.start,
                end,
            },
        })
    }

    pub(super) fn parse_do_while(&mut self) -> Result<DoWhileStmt, Diagnostic> {
        let start = self.advance();
        let body = self.parse_loop_body()?;
        self.expect(TokenKind::Keyword(Keyword::While), "'while'")
            .map_err(|d| d.with_help("the body of a 'do' loop must be followed by 'while'"))?;
        let condition = self.parse_condition("while")?;
        let semi = self.expect(TokenKind::Semi, "';'")?;
        Ok(DoWhileStmt {
            body,
            condition,
            span: Span {
                start: start.span.start,
                end: semi.span.end,
            },
        })
    }

    pub(super) fn parse_for(&mut self) -> Result<ForStmt, Diagnostic> {
        let start = self.advance();
        self.expect(TokenKind::LParen, "'('")
            .map_err(|d| d.with_help("the loop header after 'for' must be in parentheses"))?;
        let init = match self.peek().kind {
            TokenKind::Keyword(Keyword::Uint8 | Keyword::Uint16 | Keyword::Bool) => {
                ForInit::VarDecl(self.parse_var_decl()?)
            }
            TokenKind::Ident => ForInit::Assign(self.parse_assign()?),
            _ => return Err(self.unexpected("a variable declaration or an assignment")),
        };
        let condition = self.parse_expr()?;
        self.expect(TokenKind::Semi, "';'")?;
        if self.peek().kind != TokenKind::Ident {
            return Err(self.unexpected("an assignment"));
        }
        let step = self.parse_assign_without_semi()?;
        self.expect(TokenKind::RParen, "')'")?;
        let body = self.parse_loop_body()?;
        let end = body.span.end;
        Ok(ForStmt {
            init,
            condition,
            step,
            body,
            span: Span {
                start: start.span.start,
                end,
            },
        })
    }

    pub(super) fn parse_loop(&mut self) -> Result<LoopStmt, Diagnostic> {
        let start = self.advance();
        let body = self.parse_loop_body()?;
        let end = body.span.end;
        Ok(LoopStmt {
            body,
            span: Span {
                start: start.span.start,
                end,
            },
        })
    }

    fn parse_loop_body(&mut self) -> Result<Block, Diagnostic> {
        self.loop_depth += 1;
        let body = self.parse_block();
        self.loop_depth -= 1;
        body
    }
}
