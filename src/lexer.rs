pub mod cursor;
pub mod number;
pub mod token;

use crate::diagnostics::Diagnostic;
use crate::span::Span;
use cursor::Cursor;
use number::{IntError, parse_int};
use token::{Token, TokenKind};

pub struct Lexer<'a> {
    cursor: Cursor<'a>,
    diagnostics: Vec<Diagnostic>,
}

impl<'a> Lexer<'a> {
    pub fn new(src: &'a str) -> Self {
        Lexer {
            cursor: Cursor::new(src),
            diagnostics: Vec::new(),
        }
    }

    pub fn into_diagnostics(self) -> Vec<Diagnostic> {
        self.diagnostics
    }

    fn report(&mut self, message: impl Into<String>, span: Span) {
        self.diagnostics.push(Diagnostic {
            message: message.into(),
            span,
        });
    }

    fn skip_trivia(&mut self) {
        loop {
            match self.cursor.peek() {
                Some(c) if c.is_whitespace() => {
                    self.cursor.advance();
                }
                Some('/') if self.cursor.peek_next() == Some('/') => {
                    self.cursor.eat_while(|c| c != '\n');
                }
                _ => break,
            }
        }
    }

    pub fn next_token(&mut self) -> Token {
        self.skip_trivia();
        let start = self.cursor.pos();
        let kind = match self.cursor.advance() {
            None => TokenKind::Eof,
            Some(c) => self.lex_from(c, start),
        };
        Token {
            kind,
            span: Span {
                start,
                end: self.cursor.pos(),
            },
        }
    }

    fn lex_from(&mut self, c: char, start: usize) -> TokenKind {
        match c {
            '{' => TokenKind::LBrace,
            '}' => TokenKind::RBrace,
            '(' => TokenKind::LParen,
            ')' => TokenKind::RParen,
            '[' => TokenKind::LBracket,
            ']' => TokenKind::RBracket,
            ';' => TokenKind::Semi,
            ',' => TokenKind::Comma,
            '.' => TokenKind::Dot,
            '~' => TokenKind::Tilde,
            '^' => TokenKind::Caret,
            '\'' => TokenKind::Tick,
            '#' => TokenKind::Hash,
            '*' => TokenKind::Star,
            ':' => {
                if self.cursor.eat_if(':') {
                    TokenKind::ColonColon
                } else {
                    TokenKind::Colon
                }
            }
            '-' => {
                if self.cursor.eat_if('-') {
                    TokenKind::MinusMinus
                } else if self.cursor.eat_if('>') {
                    TokenKind::Arrow
                } else if self.cursor.eat_if('=') {
                    TokenKind::MinusEq
                } else {
                    TokenKind::Minus
                }
            }
            '+' => {
                if self.cursor.eat_if('+') {
                    TokenKind::PlusPlus
                } else if self.cursor.eat_if('=') {
                    TokenKind::PlusEq
                } else {
                    TokenKind::Plus
                }
            }
            '=' => {
                if self.cursor.eat_if('=') {
                    TokenKind::EqEq
                } else {
                    TokenKind::Eq
                }
            }
            '!' => {
                if self.cursor.eat_if('=') {
                    TokenKind::BangEq
                } else {
                    TokenKind::Bang
                }
            }
            '<' => {
                if self.cursor.eat_if('=') {
                    TokenKind::LtEq
                } else if self.cursor.eat_if('<') {
                    TokenKind::Shl
                } else {
                    TokenKind::Lt
                }
            }
            '>' => {
                if self.cursor.eat_if('=') {
                    TokenKind::GtEq
                } else if self.cursor.eat_if('>') {
                    TokenKind::Shr
                } else {
                    TokenKind::Gt
                }
            }
            '&' => {
                if self.cursor.eat_if('&') {
                    TokenKind::AmpAmp
                } else {
                    TokenKind::Amp
                }
            }
            '|' => {
                if self.cursor.eat_if('|') {
                    TokenKind::PipePipe
                } else {
                    TokenKind::Pipe
                }
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                self.cursor
                    .eat_while(|c| c.is_ascii_alphanumeric() || c == '_');
                TokenKind::keyword(self.cursor.slice_from(start)).unwrap_or(TokenKind::Ident)
            }
            c if c.is_ascii_digit() => self.number(c, start),
            _ => {
                let span = Span {
                    start,
                    end: self.cursor.pos(),
                };
                self.report(format!("unknown character '{}'", c), span);
                TokenKind::Error
            }
        }
    }

    fn number(&mut self, first: char, start: usize) -> TokenKind {
        if first == '0' && self.cursor.eat_if('b') {
            self.cursor.eat_while(|c| c == '0' || c == '1' || c == '_');
        } else if first == '0' && self.cursor.eat_if('x') {
            self.cursor.eat_while(|c| c.is_ascii_hexdigit() || c == '_');
        } else {
            self.cursor.eat_while(|c| c.is_ascii_digit() || c == '_');
        }
        let span = Span {
            start,
            end: self.cursor.pos(),
        };
        match parse_int(self.cursor.slice_from(start)) {
            Ok(_) => {}
            Err(IntError::NoDigits) => self.report("integer literal has no digits", span),
            Err(IntError::Overflow) => {
                self.report("integer literal is too large (maximum is 65535)", span)
            }
        }
        TokenKind::Int
    }
}

pub fn tokenize(src: &str) -> (Vec<Token>, Vec<Diagnostic>) {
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
    (tokens, lexer.into_diagnostics())
}
