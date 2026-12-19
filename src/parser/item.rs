use crate::ast::{Field, Function, Owner, Param, Static, Struct};
use crate::lexer::keyword::Keyword;
use crate::lexer::token::TokenKind;
use crate::parser::Parser;
use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;

impl<'a> Parser<'a> {
    pub(super) fn parse_function(&mut self) -> Result<Function, Diagnostic> {
        let start = self.peek();
        let return_type = self.parse_type(true)?;
        let first = self.expect(TokenKind::Ident, "a function name")?;
        let (owner, name) = if self.peek().kind == TokenKind::PathSep {
            self.advance();
            let name = self.expect(TokenKind::Ident, "a method name")?;
            let owner = Owner {
                name: self.text(first).to_string(),
                span: first.span,
            };
            (Some(owner), name)
        } else {
            (None, first)
        };
        self.expect(TokenKind::LParen, "'('")?;
        let this_span = self.parse_this(owner.is_some())?;
        let mut has_params = this_span.is_none() && self.peek().kind != TokenKind::RParen;
        if this_span.is_some() && self.peek().kind == TokenKind::Comma {
            self.advance();
            has_params = true;
        }
        let mut params = Vec::new();
        if has_params {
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
            owner,
            name: self.text(name).to_string(),
            name_span: name.span,
            this_span,
            params,
            body,
            span: Span::new(start.span.start, end),
        })
    }

    fn parse_this(&mut self, in_method: bool) -> Result<Option<Span>, Diagnostic> {
        if self.peek().kind != TokenKind::Keyword(Keyword::This) {
            return Ok(None);
        }
        let this = self.advance();
        if !in_method {
            return Err(
                Diagnostic::new("'this' is only allowed in methods", this.span)
                    .with_help("declare a method like 'uint8 Player::name(this)'"),
            );
        }
        Ok(Some(this.span))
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
