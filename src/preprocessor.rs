mod condition;
mod define;
mod include;

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::lexer::keyword::Keyword;
use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;
use crate::source::{Origin, SourceFile};
use define::{Defines, Params, is_ident_continue, is_ident_start};

struct PendingBlock {
    name: String,
    params: Option<Params>,
    name_span: Span,
}

pub struct Report {
    pub file: Rc<SourceFile>,
    pub diagnostic: Diagnostic,
}

pub fn preprocess(main: Rc<SourceFile>) -> Result<SourceFile, Vec<Report>> {
    let path = Path::new(&main.name);
    let mut preprocessor = Preprocessor {
        root: path.parent().unwrap_or(Path::new("")).to_path_buf(),
        included: HashSet::new(),
        defines: Defines::new(),
        out: String::with_capacity(main.text.len()),
        lines: 0,
        origins: Vec::new(),
        reports: Vec::new(),
    };
    if let Ok(canonical) = fs::canonicalize(path) {
        preprocessor.included.insert(canonical);
    }
    preprocessor.file(&main);

    if preprocessor.reports.is_empty() {
        Ok(SourceFile::with_origins(
            main.name.clone(),
            preprocessor.out,
            preprocessor.origins,
        ))
    } else {
        Err(preprocessor.reports)
    }
}

struct Preprocessor {
    root: PathBuf,
    included: HashSet<PathBuf>,
    defines: Defines,
    out: String,
    lines: usize,
    origins: Vec<Origin>,
    reports: Vec<Report>,
}

impl Preprocessor {
    fn origin(&mut self, file: &SourceFile, source_line: usize) {
        self.origins.push(Origin {
            line: self.lines + 1,
            name: file.name.clone(),
            source_line,
        });
    }

    fn end_line(&mut self, ending: &str) {
        self.out.push_str(ending);
        if !ending.is_empty() {
            self.lines += 1;
        }
    }

    fn report(&mut self, file: &Rc<SourceFile>, diagnostics: &mut Vec<Diagnostic>) {
        self.reports
            .extend(diagnostics.drain(..).map(|diagnostic| Report {
                file: Rc::clone(file),
                diagnostic,
            }));
    }

    fn file(&mut self, file: &Rc<SourceFile>) {
        let mut diagnostics = Vec::new();
        let mut offset = 0;
        let mut line_number = 0;
        let mut lines = file.text.split_inclusive('\n');
        let mut stack: Vec<Frame> = Vec::new();
        self.origin(file, 1);

        while let Some(line) = lines.next() {
            let (content, ending) = split_ending(line);
            let trimmed = content.trim_start();
            let line_offset = offset;
            offset += line.len();
            line_number += 1;
            let active = is_active(&stack);

            if !trimmed.starts_with('#') {
                if active {
                    self.defines
                        .expand_line(content, line_offset, &mut self.out, &mut diagnostics);
                }
                self.end_line(ending);
                continue;
            }

            let indent = content.len() - trimmed.len();
            let (word, word_pos) = directive_word(content, indent);
            if active && word == "include" {
                self.report(file, &mut diagnostics);
                match include::parse(content, line_offset, indent, word_pos + word.len()) {
                    Ok(target) => {
                        if let Err(diagnostic) = self.include(target) {
                            diagnostics.push(diagnostic);
                        }
                    }
                    Err(diagnostic) => diagnostics.push(diagnostic),
                }
                self.origin(file, line_number);
                self.end_line(ending);
                continue;
            }

            self.end_line(ending);
            if matches!(word, "ifdef" | "elifdef" | "else" | "endif") {
                let span = Span::new(line_offset + indent, line_offset + word_pos + word.len());
                let after = word_pos + word.len();
                if let Err(diagnostic) = conditional(
                    &mut stack,
                    &self.defines,
                    word,
                    content,
                    after,
                    line_offset,
                    span,
                ) {
                    diagnostics.push(diagnostic);
                }
                continue;
            }
            if !active {
                continue;
            }
            match directive(&mut self.defines, content, line_offset, indent) {
                Ok(None) => {}
                Ok(Some(block)) => {
                    let before = offset;
                    let body = read_block(&mut lines, &mut self.out, &mut offset, &mut diagnostics);
                    let consumed = count_lines(&file.text[before..offset]);
                    line_number += consumed;
                    self.lines += consumed;
                    match body {
                        Some(body) => {
                            if let Err(diagnostic) = self.defines.define(
                                &block.name,
                                block.params,
                                &body,
                                block.name_span,
                            ) {
                                diagnostics.push(diagnostic);
                            }
                        }
                        None => diagnostics.push(Diagnostic::new(
                            format!("missing '}}' to close the block of '{}'", block.name),
                            block.name_span,
                        )),
                    }
                }
                Err(diagnostic) => {
                    diagnostics.push(diagnostic);
                    if opens_block(content) {
                        let before = offset;
                        read_block(&mut lines, &mut self.out, &mut offset, &mut diagnostics);
                        let consumed = count_lines(&file.text[before..offset]);
                        line_number += consumed;
                        self.lines += consumed;
                    }
                }
            }
        }

        for frame in &stack {
            diagnostics.push(Diagnostic::new(
                "'#ifdef' is never closed, expected '#endif'",
                frame.span,
            ));
        }
        self.report(file, &mut diagnostics);
    }

    fn include(&mut self, target: include::Target) -> Result<(), Diagnostic> {
        let path = self.root.join(target.path);
        let error = |err| {
            Diagnostic::new(
                format!("cannot include '{}': {}", target.path, err),
                target.span,
            )
            .with_help("include paths start at the folder of the main file")
        };
        let canonical = fs::canonicalize(&path).map_err(error)?;
        if self.included.contains(&canonical) {
            return Ok(());
        }
        let mut text = fs::read_to_string(&canonical).map_err(error)?;
        self.included.insert(canonical);

        if text.starts_with('\u{feff}') {
            text.remove(0);
        }
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        let name = path.to_string_lossy().replace('\\', "/");
        self.file(&Rc::new(SourceFile::new(name, text)));
        Ok(())
    }
}

fn count_lines(text: &str) -> usize {
    text.matches('\n').count()
}

fn strip_comment(text: &str) -> &str {
    match text.find("//") {
        Some(i) => &text[..i],
        None => text,
    }
}

fn opens_block(content: &str) -> bool {
    let code = strip_comment(content).trim();
    let Some(rest) = code.strip_prefix('#') else {
        return false;
    };
    take_ident(rest.trim_start()) == "define" && code.ends_with('{')
}

fn read_block<'a>(
    lines: &mut impl Iterator<Item = &'a str>,
    out: &mut String,
    offset: &mut usize,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    let mut depth = 0usize;
    for line in lines.by_ref() {
        let (content, ending) = split_ending(line);
        let line_offset = *offset;
        *offset += line.len();
        out.push_str(ending);

        let code = strip_comment(content).trim();
        if depth == 0 && code == "}" {
            return Some(parts.join(" "));
        }
        if code.starts_with('#') {
            let indent = content.len() - content.trim_start().len();
            diagnostics.push(Diagnostic::new(
                "directives are not allowed inside a macro block",
                Span::new(line_offset + indent, line_offset + indent + 1),
            ));
            continue;
        }
        let opens = code.matches('{').count();
        let closes = code.matches('}').count();
        depth = (depth + opens).saturating_sub(closes);
        if !code.is_empty() {
            parts.push(code);
        }
    }
    None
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
) -> Result<Option<PendingBlock>, Diagnostic> {
    let hash_start = line_offset + indent;
    let after_hash = &content[indent + 1..];
    let word_pos = indent + 1 + (after_hash.len() - after_hash.trim_start().len());
    let word = take_ident(&content[word_pos..]);
    let span = Span::new(hash_start, line_offset + word_pos + word.len());

    match word {
        "define" => define_directive(defines, content, line_offset, word_pos + word.len(), span),
        "undef" => undef_directive(defines, content, line_offset, word_pos + word.len(), span),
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
) -> Result<Option<PendingBlock>, Diagnostic> {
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

    let body = strip_comment(&content[body_pos..]).trim();
    if body == "{" {
        return Ok(Some(PendingBlock {
            name: name.to_string(),
            params,
            name_span,
        }));
    }
    defines.define(name, params, body, name_span)?;
    Ok(None)
}

fn undef_directive(
    defines: &mut Defines,
    content: &str,
    line_offset: usize,
    rest_pos: usize,
    directive_span: Span,
) -> Result<Option<PendingBlock>, Diagnostic> {
    let rest = strip_comment(&content[rest_pos..]);
    let name_pos = rest_pos + (rest.len() - rest.trim_start().len());
    let name = take_ident(&content[name_pos..]);
    if name.is_empty() {
        return Err(
            Diagnostic::new("expected a name after #undef", directive_span)
                .with_help("write it like this: #undef NAME"),
        );
    }

    let after = name_pos + name.len();
    let tail = strip_comment(&content[after..]);
    let extra = tail.trim();
    if !extra.is_empty() {
        let start = line_offset + after + (tail.len() - tail.trim_start().len());
        return Err(Diagnostic::new(
            "unexpected text after #undef NAME",
            Span::new(start, start + extra.len()),
        ));
    }

    defines.undefine(name);
    Ok(None)
}

fn parse_params(
    content: &str,
    open: usize,
    line_offset: usize,
) -> Result<(Params, usize), Diagnostic> {
    let Some(close_rel) = content[open..].find(')') else {
        return Err(Diagnostic::new(
            "missing ')' after macro parameters",
            Span::new(line_offset + open, line_offset + open + 1),
        ));
    };
    let close = open + close_rel;
    let inner = &content[open + 1..close];
    let mut names: Vec<String> = Vec::new();
    let mut variadic = false;
    if inner.trim().is_empty() {
        return Ok((Params { names, variadic }, close + 1));
    }

    let parts: Vec<&str> = inner.split(',').collect();
    let mut pos = open + 1;
    for (index, part) in parts.iter().enumerate() {
        let lead = part.len() - part.trim_start().len();
        let start = pos + lead;
        let trimmed = part.trim();
        let (name, is_rest) = match trimmed.strip_suffix("...") {
            Some(name) => (name.trim_end(), true),
            None => (trimmed, false),
        };
        let span = Span::new(
            line_offset + start,
            line_offset + start + trimmed.len().max(1),
        );
        if take_ident(name) != name || name.is_empty() {
            return Err(Diagnostic::new("expected a parameter name", span));
        }
        if Keyword::from_text(name).is_some() {
            return Err(Diagnostic::new(
                format!("cannot use the keyword '{}' as a parameter name", name),
                span,
            ));
        }
        if names.iter().any(|p| p == name) {
            return Err(Diagnostic::new(
                format!("duplicate parameter '{}'", name),
                span,
            ));
        }
        if is_rest {
            if index + 1 != parts.len() {
                return Err(Diagnostic::new(
                    "only the last parameter can be variadic",
                    span,
                ));
            }
            variadic = true;
        }
        names.push(name.to_string());
        pos += part.len() + 1;
    }
    Ok((Params { names, variadic }, close + 1))
}

struct Frame {
    parent_active: bool,
    active: bool,
    taken: bool,
    seen_else: bool,
    span: Span,
}

fn is_active(stack: &[Frame]) -> bool {
    stack.last().is_none_or(|frame| frame.active)
}

fn directive_word(content: &str, indent: usize) -> (&str, usize) {
    let after_hash = &content[indent + 1..];
    let word_pos = indent + 1 + (after_hash.len() - after_hash.trim_start().len());
    (take_ident(&content[word_pos..]), word_pos)
}

fn conditional(
    stack: &mut Vec<Frame>,
    defines: &Defines,
    word: &str,
    content: &str,
    after: usize,
    line_offset: usize,
    span: Span,
) -> Result<(), Diagnostic> {
    let rest = strip_comment(&content[after..]);
    let base = line_offset + after;

    match word {
        "ifdef" => {
            let parent_active = is_active(stack);
            let result = if parent_active {
                condition::evaluate(rest, base, defines, word, span)
            } else {
                Ok(false)
            };
            let value = result.as_ref().copied().unwrap_or(false);
            stack.push(Frame {
                parent_active,
                active: value,
                taken: value,
                seen_else: false,
                span,
            });
            result.map(|_| ())
        }
        "elifdef" => {
            let Some(frame) = stack.last_mut() else {
                return Err(Diagnostic::new(
                    "'#elifdef' without a matching '#ifdef'",
                    span,
                ));
            };
            if frame.seen_else {
                return Err(Diagnostic::new("'#elifdef' after '#else'", span));
            }
            if !frame.parent_active {
                return Ok(());
            }
            let result = condition::evaluate(rest, base, defines, word, span);
            let value = result.as_ref().copied().unwrap_or(false);
            frame.active = !frame.taken && value;
            frame.taken |= frame.active;
            result.map(|_| ())
        }
        "else" | "endif" => {
            let extra = rest.trim();
            let extra_error = (!extra.is_empty()).then(|| {
                let lead = rest.len() - rest.trim_start().len();
                Diagnostic::new(
                    format!("unexpected text after '#{}'", word),
                    Span::new(base + lead, base + lead + extra.len()),
                )
            });
            if word == "endif" {
                if stack.pop().is_none() {
                    return Err(Diagnostic::new(
                        "'#endif' without a matching '#ifdef'",
                        span,
                    ));
                }
            } else {
                let Some(frame) = stack.last_mut() else {
                    return Err(Diagnostic::new("'#else' without a matching '#ifdef'", span));
                };
                if frame.seen_else {
                    return Err(Diagnostic::new("duplicate '#else'", span));
                }
                frame.active = frame.parent_active && !frame.taken;
                frame.taken = true;
                frame.seen_else = true;
            }
            extra_error.map_or(Ok(()), Err)
        }
        _ => Ok(()),
    }
}
