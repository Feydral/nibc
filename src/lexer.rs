pub mod cursor;
pub mod token;

use crate::span::Span;
use cursor::Cursor;
use token::{Token, TokenKind};

pub struct Lexer<'a> {
    cursor: Cursor<'a>,
}

impl<'a> Lexer<'a> {
    pub fn new(src: &'a str) -> Self {
        Lexer {
            cursor: Cursor::new(src),
        }
    }

    pub fn next_token(&mut self) -> Token {
        let start = self.cursor.pos();
        Token {
            kind: TokenKind::Eof,
            span: Span { start, end: start },
        }
    }
}

pub fn tokenize(src: &str) -> Vec<Token> {
    let mut lexer = Lexer::new(src);
    let mut tokens = Vec::new();
    loop {
        let token = lexer.next_token();
        let is_eof = token.kind == TokenKind::Eof;
        tokens.push(token);
        if is_eof {
            break;
        }
    }
    tokens
}
