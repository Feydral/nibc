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

#[derive(Debug, Clone, PartialEq, Eq)]
struct Define {
    params: Option<Vec<String>>,
    body: String,
}

#[derive(Clone, Copy)]
enum Loc {
    Line(usize),
    Fixed(Span),
}

impl Loc {
    fn span(self, start: usize, end: usize) -> Span {
        match self {
            Loc::Line(offset) => Span::new(offset + start, offset + end),
            Loc::Fixed(span) => span,
        }
    }
}

pub struct Defines {
    map: HashMap<String, Define>,
}

impl Defines {
    pub fn new() -> Self {
        Defines {
            map: HashMap::new(),
        }
    }

    pub fn define(
        &mut self,
        name: &str,
        params: Option<Vec<String>>,
        body: &str,
        name_span: Span,
    ) -> Result<(), Diagnostic> {
        if Keyword::from_text(name).is_some() {
            return Err(Diagnostic::new(
                format!("cannot define the keyword '{}'", name),
                name_span,
            ));
        }
        let define = Define {
            params,
            body: body.to_string(),
        };
        match self.map.get(name) {
            Some(existing) if *existing != define => Err(Diagnostic::new(
                format!("'{}' is already defined with a different value", name),
                name_span,
            )),
            Some(_) => Ok(()),
            None => {
                self.map.insert(name.to_string(), define);
                Ok(())
            }
        }
    }

    pub fn expand_line(
        &self,
        line: &str,
        line_offset: usize,
        out: &mut String,
        errors: &mut Vec<Diagnostic>,
    ) {
        self.expand(line, out, &mut Vec::new(), Loc::Line(line_offset), errors);
    }

    fn expand<'a>(
        &'a self,
        text: &str,
        out: &mut String,
        active: &mut Vec<&'a str>,
        loc: Loc,
        errors: &mut Vec<Diagnostic>,
    ) {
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
                let found = if is_label {
                    None
                } else {
                    self.map
                        .get_key_value(word)
                        .filter(|(name, _)| !active.contains(&name.as_str()))
                };
                let Some((name, define)) = found else {
                    out.push_str(word);
                    continue;
                };

                let Some(params) = &define.params else {
                    let here = Loc::Fixed(loc.span(start, i));
                    active.push(name);
                    self.expand(&define.body, out, active, here, errors);
                    active.pop();
                    continue;
                };

                let mut open = i;
                while open < bytes.len() && (bytes[open] == b' ' || bytes[open] == b'\t') {
                    open += 1;
                }
                if bytes.get(open) != Some(&b'(') {
                    out.push_str(word);
                    continue;
                }
                let Some((mut args, end)) = parse_call(text, open) else {
                    errors.push(Diagnostic::new(
                        format!("missing ')' in call to macro '{}'", word),
                        loc.span(start, i),
                    ));
                    out.push_str(word);
                    continue;
                };
                if params.is_empty() && args.len() == 1 && args[0].is_empty() {
                    args.clear();
                }
                let span = loc.span(start, end);
                if args.len() != params.len() {
                    errors.push(Diagnostic::new(
                        format!(
                            "macro '{}' expects {} argument{}, found {}",
                            word,
                            params.len(),
                            if params.len() == 1 { "" } else { "s" },
                            args.len()
                        ),
                        span,
                    ));
                    out.push_str(&text[start..end]);
                    i = end;
                    continue;
                }

                let mut expanded = Vec::new();
                for arg in &args {
                    let mut result = String::new();
                    self.expand(arg, &mut result, active, Loc::Fixed(span), errors);
                    expanded.push(result);
                }
                let body = substitute(&define.body, params, &expanded);
                active.push(name);
                self.expand(&body, out, active, Loc::Fixed(span), errors);
                active.pop();
                i = end;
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

fn parse_call(text: &str, open: usize) -> Option<(Vec<&str>, usize)> {
    let bytes = text.as_bytes();
    let mut args = Vec::new();
    let mut depth = 0usize;
    let mut arg_start = open + 1;
    let mut k = open + 1;
    while k < bytes.len() {
        match bytes[k] {
            b'/' if bytes.get(k + 1) == Some(&b'/') => return None,
            b'(' | b'[' | b'{' => depth += 1,
            b')' if depth == 0 => {
                args.push(text[arg_start..k].trim());
                return Some((args, k + 1));
            }
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                args.push(text[arg_start..k].trim());
                arg_start = k + 1;
            }
            _ => {}
        }
        k += 1;
    }
    None
}

fn substitute(body: &str, params: &[String], args: &[String]) -> String {
    let bytes = body.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < bytes.len() {
        let byte = bytes[i];
        if is_ident_start(byte) || byte.is_ascii_digit() {
            let start = i;
            while i < bytes.len() && is_ident_continue(bytes[i]) {
                i += 1;
            }
            let word = &body[start..i];
            match params.iter().position(|p| p == word) {
                Some(n) if is_ident_start(byte) => out.push_str(&args[n]),
                _ => out.push_str(word),
            }
        } else {
            let c = body[i..].chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}
