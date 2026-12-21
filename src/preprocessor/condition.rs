use crate::preprocessor::define::{Defines, is_ident_continue, is_ident_start};
use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;

const HELP: &str =
    "conditions only check if a name is defined, never its value. combine names with &&, || and !";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Name,
    And,
    Or,
    Not,
    Open,
    Close,
    Other,
}

#[derive(Clone, Copy)]
struct Token<'a> {
    kind: Kind,
    text: &'a str,
    start: usize,
    end: usize,
}

fn tokenize(text: &str) -> Vec<Token<'_>> {
    let bytes = text.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let byte = bytes[i];
        if byte.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        let kind = if is_ident_start(byte) {
            while i < bytes.len() && is_ident_continue(bytes[i]) {
                i += 1;
            }
            Kind::Name
        } else if byte == b'&' && bytes.get(i + 1) == Some(&b'&') {
            i += 2;
            Kind::And
        } else if byte == b'|' && bytes.get(i + 1) == Some(&b'|') {
            i += 2;
            Kind::Or
        } else if byte == b'!' && bytes.get(i + 1) != Some(&b'=') {
            i += 1;
            Kind::Not
        } else if byte == b'(' {
            i += 1;
            Kind::Open
        } else if byte == b')' {
            i += 1;
            Kind::Close
        } else {
            i += text[i..].chars().next().unwrap().len_utf8();
            while i < bytes.len()
                && !bytes[i].is_ascii_whitespace()
                && !matches!(bytes[i], b'(' | b')' | b'&' | b'|' | b'!')
            {
                i += 1;
            }
            Kind::Other
        };
        tokens.push(Token {
            kind,
            text: &text[start..i],
            start,
            end: i,
        });
    }
    tokens
}

struct Parser<'a> {
    tokens: Vec<Token<'a>>,
    pos: usize,
    defines: &'a Defines,
    base: usize,
    directive: &'a str,
    directive_span: Span,
}

impl<'a> Parser<'a> {
    fn span(&self, token: &Token) -> Span {
        Span::new(self.base + token.start, self.base + token.end)
    }

    fn unexpected(&self, token: &Token) -> Diagnostic {
        Diagnostic::new(
            format!("unexpected '{}' in '#{}'", token.text, self.directive),
            self.span(token),
        )
        .with_help(HELP)
    }

    fn peek(&self) -> Option<Token<'a>> {
        self.tokens.get(self.pos).copied()
    }

    fn or(&mut self) -> Result<bool, Diagnostic> {
        let mut value = self.and()?;
        while self.peek().is_some_and(|t| t.kind == Kind::Or) {
            self.pos += 1;
            let right = self.and()?;
            value = value || right;
        }
        Ok(value)
    }

    fn and(&mut self) -> Result<bool, Diagnostic> {
        let mut value = self.unary()?;
        while self.peek().is_some_and(|t| t.kind == Kind::And) {
            self.pos += 1;
            let right = self.unary()?;
            value = value && right;
        }
        Ok(value)
    }

    fn unary(&mut self) -> Result<bool, Diagnostic> {
        let Some(token) = self.peek() else {
            return Err(Diagnostic::new(
                format!("expected a name at the end of '#{}'", self.directive),
                self.directive_span,
            )
            .with_help(HELP));
        };
        self.pos += 1;
        match token.kind {
            Kind::Not => Ok(!self.unary()?),
            Kind::Open => {
                let value = self.or()?;
                match self.peek() {
                    Some(close) if close.kind == Kind::Close => {
                        self.pos += 1;
                        Ok(value)
                    }
                    _ => Err(Diagnostic::new("missing ')'", self.span(&token))),
                }
            }
            Kind::Name => Ok(self.defines.is_defined(token.text)),
            _ => Err(self.unexpected(&token)),
        }
    }
}

pub fn evaluate(
    text: &str,
    base: usize,
    defines: &Defines,
    directive: &str,
    directive_span: Span,
) -> Result<bool, Diagnostic> {
    let tokens = tokenize(text);
    if tokens.is_empty() {
        return Err(Diagnostic::new(
            format!("expected a name after '#{}'", directive),
            directive_span,
        )
        .with_help(HELP));
    }
    let mut parser = Parser {
        tokens,
        pos: 0,
        defines,
        base,
        directive,
        directive_span,
    };
    let value = parser.or()?;
    if let Some(token) = parser.peek() {
        return Err(parser.unexpected(&token));
    }
    Ok(value)
}
