mod control;
mod expr;
mod item;
mod stmt;

use crate::ast::{Program, Type};
use crate::lexer::keyword::Keyword;
use crate::lexer::number::parse_int;
use crate::lexer::token::{Token, TokenKind};
use crate::source::diagnostics::Diagnostic;

pub struct Parser<'a> {
    src: &'a str,
    tokens: Vec<Token>,
    pos: usize,
    loop_depth: usize,
}

impl<'a> Parser<'a> {
    pub fn new(src: &'a str, tokens: Vec<Token>) -> Self {
        Parser {
            src,
            tokens,
            pos: 0,
            loop_depth: 0,
        }
    }

    fn peek(&self) -> Token {
        self.tokens[self.pos]
    }

    fn advance(&mut self) -> Token {
        let token = self.peek();
        if token.kind != TokenKind::Eof {
            self.pos += 1;
        }
        token
    }

    fn text(&self, token: Token) -> &'a str {
        &self.src[token.span.start..token.span.end]
    }

    fn unexpected(&self, expected: &str) -> Diagnostic {
        let token = self.peek();
        let found = if token.kind == TokenKind::Eof {
            "end of file".to_string()
        } else {
            format!("'{}'", self.text(token))
        };
        Diagnostic::new(
            format!("expected {}, found {}", expected, found),
            token.span,
        )
    }

    fn expect(&mut self, kind: TokenKind, what: &str) -> Result<Token, Diagnostic> {
        if self.peek().kind == kind {
            Ok(self.advance())
        } else {
            Err(self.unexpected(what))
        }
    }

    pub fn parse_program(&mut self) -> Result<Program, Diagnostic> {
        let mut structs = Vec::new();
        let mut statics = Vec::new();
        let mut functions = Vec::new();
        let mut main = None;
        loop {
            match self.peek().kind {
                TokenKind::Eof => break,
                TokenKind::Keyword(Keyword::Main) => {
                    let keyword = self.advance();
                    let block = self.parse_block()?;
                    if main.is_some() {
                        return Err(Diagnostic::new(
                            "'main' is defined more than once",
                            keyword.span,
                        ));
                    }
                    main = Some(block);
                }
                TokenKind::Keyword(Keyword::Struct) => {
                    structs.push(self.parse_struct()?);
                }
                TokenKind::Keyword(Keyword::Static) => {
                    statics.push(self.parse_static()?);
                }
                TokenKind::Keyword(
                    Keyword::Void | Keyword::Uint8 | Keyword::Uint16 | Keyword::Bool,
                )
                | TokenKind::Ident => {
                    functions.push(self.parse_function()?);
                }
                _ => return Err(self.unexpected("a struct, a static, a function or 'main'")),
            }
        }
        let Some(main) = main else {
            return Err(Diagnostic::new("program has no 'main'", self.peek().span)
                .with_help("add a 'main { ... }' block"));
        };
        Ok(Program {
            structs,
            statics,
            functions,
            main,
        })
    }

    fn is_decl_start(&self) -> bool {
        match self.peek().kind {
            TokenKind::Keyword(Keyword::Uint8 | Keyword::Uint16 | Keyword::Bool) => true,
            TokenKind::Ident => {
                let mut pos = self.pos + 1;
                loop {
                    match self.tokens[pos].kind {
                        TokenKind::Star => pos += 1,
                        TokenKind::LBracket
                            if self.tokens[pos + 1].kind == TokenKind::Int
                                && self.tokens[pos + 2].kind == TokenKind::RBracket =>
                        {
                            pos += 3
                        }
                        _ => break,
                    }
                }
                self.tokens[pos].kind == TokenKind::Ident
            }
            _ => false,
        }
    }

    fn is_expr_start(&self) -> bool {
        matches!(
            self.peek().kind,
            TokenKind::Ident
                | TokenKind::Int
                | TokenKind::LParen
                | TokenKind::Bang
                | TokenKind::Tilde
                | TokenKind::Star
                | TokenKind::Amp
                | TokenKind::Keyword(Keyword::True | Keyword::False | Keyword::This)
        )
    }

    fn parse_type(&mut self, allow_void: bool) -> Result<Type, Diagnostic> {
        self.parse_type_with(allow_void, false)
    }

    fn parse_cast_type(&mut self) -> Result<Type, Diagnostic> {
        self.parse_type_with(false, true)
    }

    fn star_is_multiplication(&self) -> bool {
        let mut pos = self.pos;
        while self.tokens[pos].kind == TokenKind::Star {
            pos += 1;
        }
        matches!(
            self.tokens[pos].kind,
            TokenKind::Ident
                | TokenKind::Int
                | TokenKind::LParen
                | TokenKind::Bang
                | TokenKind::Tilde
                | TokenKind::Keyword(Keyword::True | Keyword::False | Keyword::This)
        )
    }

    fn parse_type_with(&mut self, allow_void: bool, in_cast: bool) -> Result<Type, Diagnostic> {
        let token = self.peek();
        let ty = match token.kind {
            TokenKind::Keyword(keyword) => type_from_keyword(keyword),
            TokenKind::Ident => Some(Type::Struct {
                name: self.text(token).to_string(),
                span: token.span,
            }),
            _ => None,
        };
        let mut ty = match ty {
            Some(ty) if allow_void || ty != Type::Void => {
                self.advance();
                ty
            }
            _ => return Err(self.unexpected("a type")),
        };
        loop {
            match self.peek().kind {
                TokenKind::Star if !(in_cast && self.star_is_multiplication()) => {
                    let star = self.advance();
                    if ty == Type::Void {
                        return Err(Diagnostic::new(
                            "pointers to 'void' are not supported",
                            token.span.to(star.span),
                        )
                        .with_help("use a pointer to a concrete type, for example 'uint8*'"));
                    }
                    ty = Type::Ptr(Box::new(ty));
                }
                TokenKind::LBracket if !in_cast => {
                    let open = self.advance();
                    if ty == Type::Void {
                        return Err(Diagnostic::new(
                            "arrays of 'void' are not supported",
                            token.span.to(open.span),
                        )
                        .with_help("use an array of a concrete type, for example 'uint8[4]'"));
                    }
                    let size = self
                        .expect(TokenKind::Int, "an array size")
                        .map_err(|d| d.with_help("the size must be an integer literal"))?;
                    let len = parse_int(self.text(size))
                        .map_err(|_| Diagnostic::new("invalid integer literal", size.span))?;
                    self.expect(TokenKind::RBracket, "']'")?;
                    ty = Type::Array {
                        elem: Box::new(ty),
                        len,
                        len_span: size.span,
                    };
                }
                _ => break,
            }
        }
        Ok(ty)
    }
}

fn type_from_keyword(keyword: Keyword) -> Option<Type> {
    match keyword {
        Keyword::Void => Some(Type::Void),
        Keyword::Uint8 => Some(Type::Uint8),
        Keyword::Uint16 => Some(Type::Uint16),
        Keyword::Bool => Some(Type::Bool),
        _ => None,
    }
}
