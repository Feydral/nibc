use super::Parser;
use crate::ast::{Function, Param};
use crate::lexer::token::TokenKind;
use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;

impl<'a> Parser<'a> {
    pub(super) fn parse_function(&mut self) -> Result<Function, Diagnostic> {
        let start = self.peek();
        let return_type = self.parse_type(true)?;
        let name = self.expect(TokenKind::Ident, "a function name")?;
        self.expect(TokenKind::LParen, "'('")?;
        let mut params = Vec::new();
        if self.peek().kind != TokenKind::RParen {
            loop {
                params.push(self.parse_param()?);
                if self.peek().kind != TokenKind::Comma {
                    break;
                }
                self.advance();
            }
        }
        self.expect(TokenKind::RParen, "',' or ')'")?;
        let body = self.parse_block()?;
        let end = body.span.end;
        Ok(Function {
            return_type,
            name: self.text(name).to_string(),
            name_span: name.span,
            params,
            body,
            span: Span {
                start: start.span.start,
                end,
            },
        })
    }

    fn parse_param(&mut self) -> Result<Param, Diagnostic> {
        let start = self.peek();
        let ty = self.parse_type(false)?;
        let name = self.expect(TokenKind::Ident, "a parameter name")?;
        Ok(Param {
            ty,
            name: self.text(name).to_string(),
            name_span: name.span,
            span: Span {
                start: start.span.start,
                end: name.span.end,
            },
        })
    }
}
