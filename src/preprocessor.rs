mod define;

use crate::lexer::keyword::Keyword;
use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;
use define::{Defines, is_ident_continue, is_ident_start};

pub fn preprocess(text: &str) -> Result<String, Vec<Diagnostic>> {
    let mut defines = Defines::new();
    let mut diagnostics = Vec::new();
    let mut out = String::with_capacity(text.len());
    let mut offset = 0;

    for line in text.split_inclusive('\n') {
        let (content, ending) = split_ending(line);
        let trimmed = content.trim_start();
        if trimmed.starts_with('#') {
            let indent = content.len() - trimmed.len();
            if let Err(diagnostic) = directive(&mut defines, content, offset, indent) {
                diagnostics.push(diagnostic);
            }
        } else {
            defines.expand_line(content, offset, &mut out, &mut diagnostics);
        }
        out.push_str(ending);
        offset += line.len();
    }

    if diagnostics.is_empty() {
        Ok(out)
    } else {
        Err(diagnostics)
    }
}

fn split_ending(line: &str) -> (&str, &str) {
    if let Some(content) = line.strip_suffix("\r\n") {
        (content, "\r\n")
    } else if let Some(content) = line.strip_suffix('\n') {
        (content, "\n")
    } else {
        (line, "")
    }
}

fn take_ident(text: &str) -> &str {
    let bytes = text.as_bytes();
    if bytes.is_empty() || !is_ident_start(bytes[0]) {
        return "";
    }
    let end = bytes
        .iter()
        .position(|&b| !is_ident_continue(b))
        .unwrap_or(bytes.len());
    &text[..end]
}

fn directive(
    defines: &mut Defines,
    content: &str,
    line_offset: usize,
    indent: usize,
) -> Result<(), Diagnostic> {
    let hash_start = line_offset + indent;
    let after_hash = &content[indent + 1..];
    let word_pos = indent + 1 + (after_hash.len() - after_hash.trim_start().len());
    let word = take_ident(&content[word_pos..]);
    let span = Span::new(hash_start, line_offset + word_pos + word.len());

    match word {
        "define" => define_directive(defines, content, line_offset, word_pos + word.len(), span),
        _ => Err(Diagnostic::new(
            format!(
                "unknown directive '{}'",
                &content[indent..word_pos + word.len()]
            ),
            span,
        )),
    }
}

fn define_directive(
    defines: &mut Defines,
    content: &str,
    line_offset: usize,
    rest_pos: usize,
    directive_span: Span,
) -> Result<(), Diagnostic> {
    let rest = &content[rest_pos..];
    let spaces = rest.len() - rest.trim_start().len();
    let name_pos = rest_pos + spaces;
    let name = take_ident(&content[name_pos..]);
    if name.is_empty() {
        return Err(
            Diagnostic::new("expected a name after #define", directive_span)
                .with_help("write it like this: #define NAME value"),
        );
    }
    let name_span = Span::new(line_offset + name_pos, line_offset + name_pos + name.len());

    let mut body_pos = name_pos + name.len();
    let mut params = None;
    if content[body_pos..].starts_with('(') {
        let (list, end) = parse_params(content, body_pos, line_offset)?;
        params = Some(list);
        body_pos = end;
    }

    let raw = &content[body_pos..];
    let raw = match raw.find("//") {
        Some(i) => &raw[..i],
        None => raw,
    };
    defines.define(name, params, raw.trim(), name_span)
}

fn parse_params(
    content: &str,
    open: usize,
    line_offset: usize,
) -> Result<(Vec<String>, usize), Diagnostic> {
    let Some(close_rel) = content[open..].find(')') else {
        return Err(Diagnostic::new(
            "missing ')' after macro parameters",
            Span::new(line_offset + open, line_offset + open + 1),
        ));
    };
    let close = open + close_rel;
    let inner = &content[open + 1..close];
    let mut params: Vec<String> = Vec::new();
    if inner.trim().is_empty() {
        return Ok((params, close + 1));
    }

    let mut pos = open + 1;
    for part in inner.split(',') {
        let lead = part.len() - part.trim_start().len();
        let start = pos + lead;
        let name = part.trim();
        let span = Span::new(line_offset + start, line_offset + start + name.len().max(1));
        if take_ident(name) != name || name.is_empty() {
            return Err(Diagnostic::new("expected a parameter name", span));
        }
        if Keyword::from_text(name).is_some() {
            return Err(Diagnostic::new(
                format!("cannot use the keyword '{}' as a parameter name", name),
                span,
            ));
        }
        if params.iter().any(|p| p == name) {
            return Err(Diagnostic::new(
                format!("duplicate parameter '{}'", name),
                span,
            ));
        }
        params.push(name.to_string());
        pos += part.len() + 1;
    }
    Ok((params, close + 1))
}
