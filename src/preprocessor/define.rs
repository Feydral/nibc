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
pub struct Params {
    pub names: Vec<String>,
    pub variadic: bool,
}

impl Params {
    fn fixed(&self) -> usize {
        self.names.len() - self.variadic as usize
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Define {
    params: Option<Params>,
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

    pub fn undefine(&mut self, name: &str) {
        self.map.remove(name);
    }

    pub fn is_defined(&self, name: &str) -> bool {
        self.map.contains_key(name)
    }

    pub fn define(
        &mut self,
        name: &str,
        params: Option<Params>,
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
        let pending = self.expand(line, out, &mut Vec::new(), Loc::Line(line_offset), errors);
        if let Some((name, _)) = pending {
            out.push_str(name);
        }
    }

    fn expand_to_string<'a>(
        &'a self,
        text: &str,
        active: &mut Vec<&'a str>,
        loc: Loc,
        errors: &mut Vec<Diagnostic>,
    ) -> String {
        let mut result = String::new();
        if let Some((name, _)) = self.expand(text, &mut result, active, loc, errors) {
            result.push_str(name);
        }
        result
    }

    fn expand<'a>(
        &'a self,
        text: &str,
        out: &mut String,
        active: &mut Vec<&'a str>,
        loc: Loc,
        errors: &mut Vec<Diagnostic>,
    ) -> Option<Pending<'a>> {
        let bytes = text.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let byte = bytes[i];
            if byte == b'/' && bytes.get(i + 1) == Some(&b'/') {
                out.push_str(&text[i..]);
                return None;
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
                let name = name.as_str();

                let mut pending = match &define.params {
                    None => {
                        let here = Loc::Fixed(loc.span(start, i));
                        active.push(name);
                        let pending = self.expand(&define.body, out, active, here, errors);
                        active.pop();
                        pending
                    }
                    Some(params) => {
                        let open = skip_blanks(bytes, i);
                        if bytes.get(open) != Some(&b'(') {
                            if open >= bytes.len() {
                                return Some((name, define));
                            }
                            out.push_str(word);
                            continue;
                        }
                        let Some((args, end)) = parse_call(text, open) else {
                            errors.push(Diagnostic::new(
                                format!("missing ')' in call to macro '{}'", word),
                                loc.span(start, i),
                            ));
                            out.push_str(word);
                            continue;
                        };
                        let span = loc.span(start, end);
                        let original = &text[start..end];
                        i = end;
                        self.call(
                            name, define, params, args, original, span, out, active, errors,
                        )
                    }
                };

                while let Some((pending_name, pending_define)) = pending.take() {
                    let Some(params) = &pending_define.params else {
                        out.push_str(pending_name);
                        break;
                    };
                    let open = skip_blanks(bytes, i);
                    if bytes.get(open) == Some(&b'(') {
                        match parse_call(text, open) {
                            Some((args, end)) => {
                                let span = loc.span(start, end);
                                let original = &text[start..end];
                                i = end;
                                pending = self.call(
                                    pending_name,
                                    pending_define,
                                    params,
                                    args,
                                    original,
                                    span,
                                    out,
                                    active,
                                    errors,
                                );
                            }
                            None => {
                                errors.push(Diagnostic::new(
                                    format!("missing ')' in call to macro '{}'", pending_name),
                                    loc.span(start, i),
                                ));
                                out.push_str(pending_name);
                            }
                        }
                    } else if open >= bytes.len() {
                        return Some((pending_name, pending_define));
                    } else {
                        out.push_str(pending_name);
                    }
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
        None
    }

    #[allow(clippy::too_many_arguments)]
    fn call<'a>(
        &'a self,
        name: &'a str,
        define: &'a Define,
        params: &Params,
        mut args: Vec<&str>,
        original: &str,
        span: Span,
        out: &mut String,
        active: &mut Vec<&'a str>,
        errors: &mut Vec<Diagnostic>,
    ) -> Option<Pending<'a>> {
        let fixed = params.fixed();
        if fixed == 0 && args.len() == 1 && args[0].is_empty() {
            args.clear();
        }
        let wrong_count = if params.variadic {
            args.len() < fixed
        } else {
            args.len() != fixed
        };
        if wrong_count {
            errors.push(Diagnostic::new(
                format!(
                    "macro '{}' expects {}{} argument{}, found {}",
                    name,
                    if params.variadic { "at least " } else { "" },
                    fixed,
                    plural(fixed),
                    args.len()
                ),
                span,
            ));
            out.push_str(original);
            return None;
        }

        let mut expanded = Vec::new();
        for arg in &args {
            expanded.push(self.expand_to_string(arg, active, Loc::Fixed(span), errors));
        }
        let body = match substitute(&define.body, params, &expanded) {
            Ok(body) => body,
            Err(message) => {
                errors.push(Diagnostic::new(message, span));
                out.push_str(original);
                return None;
            }
        };
        active.push(name);
        let pending = self.expand(&body, out, active, Loc::Fixed(span), errors);
        active.pop();
        pending
    }
}

type Pending<'a> = (&'a str, &'a Define);

fn skip_blanks(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && (bytes[i] == b' ' || bytes[i] == b'\t') {
        i += 1;
    }
    i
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

fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

fn substitute(body: &str, params: &Params, args: &[String]) -> Result<String, String> {
    let fixed = params.fixed();
    let fixed_names = &params.names[..fixed];
    let rest_name = if params.variadic {
        Some(params.names[fixed].as_str())
    } else {
        None
    };
    let rest = &args[fixed..];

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
            if !is_ident_start(byte) {
                out.push_str(word);
            } else if Some(word) == rest_name {
                if bytes.get(i) == Some(&b'.')
                    && bytes.get(i + 1).is_some_and(|&b| is_ident_start(b))
                {
                    let member_start = i + 1;
                    let mut member_end = member_start;
                    while member_end < bytes.len() && is_ident_continue(bytes[member_end]) {
                        member_end += 1;
                    }
                    let member = &body[member_start..member_end];
                    if member != "length" {
                        return Err(format!(
                            "unknown member '{}' of '{}', only '.length' exists",
                            member, word
                        ));
                    }
                    out.push_str(&rest.len().to_string());
                    i = member_end;
                } else if bytes.get(i) == Some(&b'[') {
                    let Some(close) = body[i..].find(']') else {
                        return Err(format!("missing ']' after '{}['", word));
                    };
                    let inner = body[i + 1..i + close].trim();
                    let value = match fixed_names.iter().position(|p| p == inner) {
                        Some(n) => args[n].trim(),
                        None => inner,
                    };
                    let Ok(index) = value.parse::<usize>() else {
                        return Err(format!(
                            "the index of '{}' must be a constant number, found '{}'",
                            word, value
                        ));
                    };
                    let Some(item) = rest.get(index) else {
                        return Err(format!(
                            "index {} is out of range, '{}' has {} argument{}",
                            index,
                            word,
                            rest.len(),
                            plural(rest.len())
                        ));
                    };
                    out.push_str(item);
                    i += close + 1;
                } else {
                    out.push_str(&rest.join(", "));
                }
            } else {
                match fixed_names.iter().position(|p| p == word) {
                    Some(n) => out.push_str(&args[n]),
                    None => out.push_str(word),
                }
            }
        } else {
            let c = body[i..].chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
        }
    }
    Ok(out)
}
