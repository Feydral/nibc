use crate::ast::{Block, Program, Stmt, VarDecl};
use crate::diagnostics::Diagnostic;
use crate::lexer::keyword::Keyword;
use crate::lexer::number::parse_int;
use crate::lexer::token::{Token, TokenKind};
use crate::span::Span;

pub struct Parser<'a> {
    src: &'a str,
    tokens: Vec<Token>,
    pos: usize,
}

impl<'a> Parser<'a> {
    pub fn new(src: &'a str, tokens: Vec<Token>) -> Self {
        Parser {
            src,
            tokens,
            pos: 0,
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
        self.expect(TokenKind::Keyword(Keyword::Main), "'main'")?;
        let main = self.parse_block()?;
        self.expect(TokenKind::Eof, "end of file")?;
        Ok(Program { main })
    }

    fn parse_block(&mut self) -> Result<Block, Diagnostic> {
        let open = self.expect(TokenKind::LBrace, "'{'")?;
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
            TokenKind::Keyword(Keyword::Uint8) => Ok(Stmt::VarDecl(self.parse_var_decl()?)),
            _ => Err(self.unexpected("a statement")),
        }
    }

    fn parse_var_decl(&mut self) -> Result<VarDecl, Diagnostic> {
        let start = self.advance();
        let name = self.expect(TokenKind::Ident, "a variable name")?;
        self.expect(TokenKind::Eq, "'='")?;
        let int = self.expect(TokenKind::Int, "an integer literal")?;
        let value = parse_int(self.text(int))
            .map_err(|_| Diagnostic::new("invalid integer literal", int.span))?;
        let semi = self.expect(TokenKind::Semi, "';'")?;
        Ok(VarDecl {
            name: self.text(name).to_string(),
            value,
            span: Span {
                start: start.span.start,
                end: semi.span.end,
            },
        })
    }
}
