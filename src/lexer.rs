pub mod cursor;
pub mod keyword;
pub mod number;
pub mod token;

use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;
use cursor::Cursor;
use keyword::Keyword;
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
            span: Span::new(start, self.cursor.pos()),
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
            '^' => {
                if self.cursor.eat_if('=') {
                    TokenKind::CaretEq
                } else {
                    TokenKind::Caret
                }
            }
            '\'' => TokenKind::Tick,
            '#' => TokenKind::Hash,
            '*' => {
                if self.cursor.eat_if('=') {
                    TokenKind::StarEq
                } else {
                    TokenKind::Star
                }
            }
            '/' => {
                if self.cursor.eat_if('=') {
                    TokenKind::SlashEq
                } else {
                    TokenKind::Slash
                }
            }
            '%' => {
                if self.cursor.eat_if('=') {
                    TokenKind::PercentEq
                } else {
                    TokenKind::Percent
                }
            }
            ':' => {
                if self.cursor.eat_if(':') {
                    TokenKind::PathSep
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
                    if self.cursor.eat_if('=') {
                        TokenKind::ShlEq
                    } else {
                        TokenKind::Shl
                    }
                } else {
                    TokenKind::Lt
                }
            }
            '>' => {
                if self.cursor.eat_if('=') {
                    TokenKind::GtEq
                } else if self.cursor.eat_if('>') {
                    if self.cursor.eat_if('=') {
                        TokenKind::ShrEq
                    } else {
                        TokenKind::Shr
                    }
                } else {
                    TokenKind::Gt
                }
            }
            '&' => {
                if self.cursor.eat_if('&') {
                    TokenKind::AmpAmp
                } else if self.cursor.eat_if('=') {
                    TokenKind::AmpEq
                } else {
                    TokenKind::Amp
                }
            }
            '|' => {
                if self.cursor.eat_if('|') {
                    TokenKind::PipePipe
                } else if self.cursor.eat_if('=') {
                    TokenKind::PipeEq
                } else {
                    TokenKind::Pipe
                }
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                self.cursor
                    .eat_while(|c| c.is_ascii_alphanumeric() || c == '_');
                Keyword::from_text(self.cursor.slice_from(start))
                    .map(TokenKind::Keyword)
                    .unwrap_or(TokenKind::Ident)
            }
            c if c.is_ascii_digit() => self.number(c, start),
            _ => {
                let span = Span::new(start, self.cursor.pos());
                let diagnostic = Diagnostic::new(format!("unknown character '{}'", c), span);
                self.diagnostics.push(diagnostic);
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
        let span = Span::new(start, self.cursor.pos());
        let text = self.cursor.slice_from(start);
        match parse_int(text) {
            Ok(_) => {}
            Err(IntError::NoDigits) => {
                let mut diagnostic = Diagnostic::new("integer literal has no digits", span);
                if text.starts_with("0b") {
                    diagnostic = diagnostic
                        .with_help("add at least one binary digit after '0b', for example 0b1010");
                } else if text.starts_with("0x") {
                    diagnostic = diagnostic
                        .with_help("add at least one hex digit after '0x', for example 0xFF");
                }
                self.diagnostics.push(diagnostic);
            }
            Err(IntError::Overflow) => {
                self.diagnostics.push(
                    Diagnostic::new("integer literal is too large", span)
                        .with_help("the largest supported value is 65535 (0xFFFF)"),
                );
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
