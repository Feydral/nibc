use crate::ast::{Field, Function, Param, Static, Struct};
use crate::lexer::token::TokenKind;
use crate::parser::Parser;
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
            span: Span::new(start.span.start, end),
        })
    }

    pub(super) fn parse_struct(&mut self) -> Result<Struct, Diagnostic> {
        let start = self.advance();
        let name = self.expect(TokenKind::Ident, "a struct name")?;
        self.expect(TokenKind::LBrace, "'{'")?;
        let mut fields = Vec::new();
        while self.peek().kind != TokenKind::RBrace {
            fields.push(self.parse_field()?);
            if self.peek().kind != TokenKind::Comma {
                break;
            }
            self.advance();
        }
        let close = self.expect(TokenKind::RBrace, "',' or '}'")?;
        Ok(Struct {
            name: self.text(name).to_string(),
            name_span: name.span,
            fields,
            span: start.span.to(close.span),
        })
    }

    fn parse_field(&mut self) -> Result<Field, Diagnostic> {
        let start = self.peek();
        let ty = self.parse_type(false)?;
        let name = self.expect(TokenKind::Ident, "a field name")?;
        Ok(Field {
            ty,
            name: self.text(name).to_string(),
            name_span: name.span,
            span: start.span.to(name.span),
        })
    }

    pub(super) fn parse_static(&mut self) -> Result<Static, Diagnostic> {
        let start = self.advance();
        let ty = self.parse_type(false)?;
        let name = self.expect(TokenKind::Ident, "a static name")?;
        let semi = self.expect(TokenKind::Semi, "';'").map_err(|d| {
            d.with_help("statics are zero-initialized and cannot have an initial value")
        })?;
        Ok(Static {
            ty,
            name: self.text(name).to_string(),
            name_span: name.span,
            span: start.span.to(semi.span),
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
            span: start.span.to(name.span),
        })
    }
}
