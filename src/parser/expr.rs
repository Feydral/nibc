use crate::ast::expr::{Expr, FieldInit};
use crate::ast::ops::{BinaryOp, UnaryOp};
use crate::lexer::keyword::Keyword;
use crate::lexer::number::parse_int;
use crate::lexer::token::{Token, TokenKind};
use crate::parser::Parser;
use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;

impl<'a> Parser<'a> {
    pub(super) fn parse_expr(&mut self) -> Result<Expr, Diagnostic> {
        self.parse_or()
    }

    fn parse_or(&mut self) -> Result<Expr, Diagnostic> {
        self.parse_binary_level(Self::parse_and, &[(TokenKind::PipePipe, BinaryOp::Or)])
    }

    fn parse_and(&mut self) -> Result<Expr, Diagnostic> {
        self.parse_binary_level(Self::parse_equality, &[(TokenKind::AmpAmp, BinaryOp::And)])
    }

    fn parse_equality(&mut self) -> Result<Expr, Diagnostic> {
        let lhs = self.parse_relational()?;
        let op = match self.peek().kind {
            TokenKind::EqEq => BinaryOp::Eq,
            TokenKind::BangEq => BinaryOp::Ne,
            _ => return Ok(lhs),
        };
        self.advance();
        let rhs = self.parse_relational()?;
        Ok(Expr::Binary {
            op,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        })
    }

    fn parse_relational(&mut self) -> Result<Expr, Diagnostic> {
        let lhs = self.parse_bit_or()?;
        let op = match self.peek().kind {
            TokenKind::Lt => BinaryOp::Lt,
            TokenKind::LtEq => BinaryOp::Le,
            TokenKind::Gt => BinaryOp::Gt,
            TokenKind::GtEq => BinaryOp::Ge,
            _ => return Ok(lhs),
        };
        self.advance();
        let rhs = self.parse_bit_or()?;
        Ok(Expr::Binary {
            op,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        })
    }

    fn parse_binary_level(
        &mut self,
        next: fn(&mut Self) -> Result<Expr, Diagnostic>,
        ops: &[(TokenKind, BinaryOp)],
    ) -> Result<Expr, Diagnostic> {
        let mut lhs = next(self)?;
        loop {
            let kind = self.peek().kind;
            let Some(&(_, op)) = ops.iter().find(|(k, _)| *k == kind) else {
                break;
            };
            self.advance();
            let rhs = next(self)?;
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_bit_or(&mut self) -> Result<Expr, Diagnostic> {
        self.parse_binary_level(Self::parse_bit_xor, &[(TokenKind::Pipe, BinaryOp::BitOr)])
    }

    fn parse_bit_xor(&mut self) -> Result<Expr, Diagnostic> {
        self.parse_binary_level(Self::parse_bit_and, &[(TokenKind::Caret, BinaryOp::BitXor)])
    }

    fn parse_bit_and(&mut self) -> Result<Expr, Diagnostic> {
        self.parse_binary_level(Self::parse_shift, &[(TokenKind::Amp, BinaryOp::BitAnd)])
    }

    fn parse_shift(&mut self) -> Result<Expr, Diagnostic> {
        self.parse_binary_level(
            Self::parse_additive,
            &[
                (TokenKind::Shl, BinaryOp::Shl),
                (TokenKind::Shr, BinaryOp::Shr),
            ],
        )
    }

    fn parse_additive(&mut self) -> Result<Expr, Diagnostic> {
        self.parse_binary_level(
            Self::parse_multiplicative,
            &[
                (TokenKind::Plus, BinaryOp::Add),
                (TokenKind::Minus, BinaryOp::Sub),
            ],
        )
    }

    fn parse_multiplicative(&mut self) -> Result<Expr, Diagnostic> {
        self.parse_binary_level(
            Self::parse_cast,
            &[
                (TokenKind::Star, BinaryOp::Mul),
                (TokenKind::Slash, BinaryOp::Div),
                (TokenKind::Percent, BinaryOp::Mod),
            ],
        )
    }

    fn parse_cast(&mut self) -> Result<Expr, Diagnostic> {
        let mut expr = self.parse_unary()?;
        while self.peek().kind == TokenKind::Keyword(Keyword::As) {
            self.advance();
            let ty = self.parse_cast_type()?;
            let end = self.tokens[self.pos - 1].span.end;
            expr = Expr::Cast {
                span: Span::new(expr.span().start, end),
                operand: Box::new(expr),
                ty,
            };
        }
        Ok(expr)
    }

    fn parse_unary(&mut self) -> Result<Expr, Diagnostic> {
        let token = self.peek();
        let op = match token.kind {
            TokenKind::Bang => UnaryOp::Not,
            TokenKind::Tilde => UnaryOp::BitNot,
            TokenKind::Amp => UnaryOp::AddrOf,
            TokenKind::Star => UnaryOp::Deref,
            _ => return self.parse_postfix(),
        };
        self.advance();
        let operand = self.parse_unary()?;
        let span = token.span.to(operand.span());
        Ok(Expr::Unary {
            op,
            operand: Box::new(operand),
            span,
        })
    }

    fn parse_postfix(&mut self) -> Result<Expr, Diagnostic> {
        let mut expr = self.parse_primary()?;
        loop {
            match self.peek().kind {
                TokenKind::Dot | TokenKind::Arrow => expr = self.parse_member(expr)?,
                TokenKind::LBracket => {
                    self.advance();
                    let index = self.parse_expr()?;
                    let close = self.expect(TokenKind::RBracket, "']'")?;
                    expr = Expr::Index {
                        span: expr.span().to(close.span),
                        base: Box::new(expr),
                        index: Box::new(index),
                    };
                }
                _ => break,
            }
        }
        Ok(expr)
    }

    fn parse_member(&mut self, mut expr: Expr) -> Result<Expr, Diagnostic> {
        let op = self.advance();
        if op.kind == TokenKind::Arrow {
            expr = Expr::Unary {
                op: UnaryOp::Deref,
                span: expr.span().to(op.span),
                operand: Box::new(expr),
            };
        }
        let name = self.expect(TokenKind::Ident, "a field or method name")?;
        let name_text = self.text(name).to_string();
        if self.peek().kind == TokenKind::LParen {
            let (args, close) = self.parse_args()?;
            return Ok(Expr::MethodCall {
                span: expr.span().to(close),
                receiver: Box::new(expr),
                name: name_text,
                name_span: name.span,
                args,
            });
        }
        Ok(Expr::Field {
            span: expr.span().to(name.span),
            base: Box::new(expr),
            name: name_text,
            name_span: name.span,
        })
    }

    fn parse_args(&mut self) -> Result<(Vec<Expr>, Span), Diagnostic> {
        self.expect(TokenKind::LParen, "'('")?;
        let mut args = Vec::new();
        if self.peek().kind != TokenKind::RParen {
            loop {
                args.push(self.parse_expr()?);
                if self.peek().kind != TokenKind::Comma {
                    break;
                }
                self.advance();
            }
        }
        let close = self.expect(TokenKind::RParen, "',' or ')'")?;
        Ok((args, close.span))
    }

    fn parse_call(&mut self, name: Token) -> Result<Expr, Diagnostic> {
        let (args, close) = self.parse_args()?;
        Ok(Expr::Call {
            name: self.text(name).to_string(),
            name_span: name.span,
            args,
            span: name.span.to(close),
        })
    }

    fn parse_static_call(&mut self, owner: Token) -> Result<Expr, Diagnostic> {
        self.advance();
        let name = self.expect(TokenKind::Ident, "a method name")?;
        let (args, close) = self.parse_args()?;
        Ok(Expr::StaticCall {
            owner: self.text(owner).to_string(),
            owner_span: owner.span,
            name: self.text(name).to_string(),
            name_span: name.span,
            args,
            span: owner.span.to(close),
        })
    }

    fn parse_array_literal(&mut self) -> Result<Expr, Diagnostic> {
        let open = self.advance();
        let first = self.parse_expr()?;
        if self.peek().kind == TokenKind::Semi {
            self.advance();
            let count = self
                .expect(TokenKind::Int, "an array length")
                .map_err(|d| d.with_help("the length must be an integer literal"))?;
            let value = parse_int(self.text(count))
                .map_err(|_| Diagnostic::new("invalid integer literal", count.span))?;
            let close = self.expect(TokenKind::RBracket, "']'")?;
            return Ok(Expr::ArrayRepeat {
                value: Box::new(first),
                count: value,
                count_span: count.span,
                span: open.span.to(close.span),
            });
        }
        let mut elems = vec![first];
        while self.peek().kind == TokenKind::Comma {
            self.advance();
            if self.peek().kind == TokenKind::RBracket {
                break;
            }
            elems.push(self.parse_expr()?);
        }
        let close = self.expect(TokenKind::RBracket, "',' or ']'")?;
        Ok(Expr::ArrayLit {
            elems,
            span: open.span.to(close.span),
        })
    }

    fn parse_struct_literal(&mut self, name: Token) -> Result<Expr, Diagnostic> {
        self.advance();
        let mut fields = Vec::new();
        while self.peek().kind != TokenKind::RBrace {
            let field = self.expect(TokenKind::Ident, "a field name")?;
            self.expect(TokenKind::Colon, "':'")?;
            fields.push(FieldInit {
                name: self.text(field).to_string(),
                name_span: field.span,
                value: self.parse_expr()?,
            });
            if self.peek().kind != TokenKind::Comma {
                break;
            }
            self.advance();
        }
        let close = self.expect(TokenKind::RBrace, "',' or '}'")?;
        Ok(Expr::Struct {
            name: self.text(name).to_string(),
            name_span: name.span,
            fields,
            span: name.span.to(close.span),
        })
    }

    fn parse_primary(&mut self) -> Result<Expr, Diagnostic> {
        let token = self.peek();
        match token.kind {
            TokenKind::Keyword(Keyword::True | Keyword::False) => {
                self.advance();
                Ok(Expr::Bool {
                    value: token.kind == TokenKind::Keyword(Keyword::True),
                    span: token.span,
                })
            }
            TokenKind::Int => {
                self.advance();
                let value = parse_int(self.text(token))
                    .map_err(|_| Diagnostic::new("invalid integer literal", token.span))?;
                Ok(Expr::Int {
                    value,
                    span: token.span,
                })
            }
            TokenKind::Keyword(Keyword::Sizeof) => {
                self.advance();
                self.expect(TokenKind::LParen, "'('")?;
                let ty = self.parse_type(false)?;
                let close = self
                    .expect(TokenKind::RParen, "')'")
                    .map_err(|d| d.with_help("sizeof only takes a type, not an expression"))?;
                Ok(Expr::Sizeof {
                    ty,
                    span: token.span.to(close.span),
                })
            }
            TokenKind::LBracket => self.parse_array_literal(),
            TokenKind::Keyword(Keyword::This) => {
                self.advance();
                Ok(Expr::Var {
                    name: self.text(token).to_string(),
                    span: token.span,
                })
            }
            TokenKind::Ident => {
                self.advance();
                match self.peek().kind {
                    TokenKind::LParen => return self.parse_call(token),
                    TokenKind::PathSep => return self.parse_static_call(token),
                    TokenKind::LBrace => return self.parse_struct_literal(token),
                    _ => {}
                }
                Ok(Expr::Var {
                    name: self.text(token).to_string(),
                    span: token.span,
                })
            }
            TokenKind::LParen => {
                self.advance();
                let inner = self.parse_expr()?;
                self.expect(TokenKind::RParen, "')'")?;
                Ok(inner)
            }
            _ => Err(self.unexpected("an expression")),
        }
    }
}
