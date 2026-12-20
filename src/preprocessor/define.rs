use std::collections::HashMap;

use crate::lexer::keyword::Keyword;
use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;

pub fn is_ident_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

pub fn is_ident_continue(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

pub struct Defines {
    map: HashMap<String, String>,
}

impl Defines {
    pub fn new() -> Self {
        Defines {
            map: HashMap::new(),
        }
    }

    pub fn define(&mut self, name: &str, body: &str, name_span: Span) -> Result<(), Diagnostic> {
        if Keyword::from_text(name).is_some() {
            return Err(Diagnostic::new(
                format!("cannot define the keyword '{}'", name),
                name_span,
            ));
        }
        match self.map.get(name) {
            Some(existing) if existing != body => Err(Diagnostic::new(
                format!("'{}' is already defined with a different value", name),
                name_span,
            )),
            Some(_) => Ok(()),
            None => {
                self.map.insert(name.to_string(), body.to_string());
                Ok(())
            }
        }
    }

    pub fn expand_line<'a>(&'a self, line: &'a str, out: &mut String) {
        self.expand(line, out, &mut Vec::new());
    }

    fn expand<'a>(&'a self, text: &'a str, out: &mut String, active: &mut Vec<&'a str>) {
        let bytes = text.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let byte = bytes[i];
            if byte == b'/' && bytes.get(i + 1) == Some(&b'/') {
                out.push_str(&text[i..]);
                return;
            }
            if is_ident_start(byte) {
                let start = i;
                while i < bytes.len() && is_ident_continue(bytes[i]) {
                    i += 1;
                }
                let word = &text[start..i];
                let is_label = start > 0 && bytes[start - 1] == b'\'';
                match self.map.get_key_value(word) {
                    Some((name, body)) if !is_label && !active.contains(&name.as_str()) => {
                        active.push(name);
                        self.expand(body, out, active);
                        active.pop();
                    }
                    _ => out.push_str(word),
                }
            } else if byte.is_ascii_digit() {
                let start = i;
                while i < bytes.len() && is_ident_continue(bytes[i]) {
                    i += 1;
                }
                out.push_str(&text[start..i]);
            } else {
                let c = text[i..].chars().next().unwrap();
                out.push(c);
                i += c.len_utf8();
            }
        }
    }
}
