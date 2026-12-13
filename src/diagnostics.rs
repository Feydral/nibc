use crate::source::SourceFile;
use crate::span::Span;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub message: String,
    pub span: Span,
}

pub fn render(file: &SourceFile, diagnostic: &Diagnostic) -> String {
    let (line, col) = file.line_col(diagnostic.span.start);
    let line_text = file.line_text(line);
    let pad = " ".repeat(line.to_string().len());

    let available = line_text.chars().count().saturating_sub(col - 1);
    let span_chars = file.text[diagnostic.span.start..diagnostic.span.end]
        .chars()
        .count();
    let carets = span_chars.min(available).max(1);

    let indent: String = line_text
        .chars()
        .take(col - 1)
        .map(|c| if c == '\t' { '\t' } else { ' ' })
        .collect();

    format!(
        "error: {}\n{}--> {}:{}:{}\n{} |\n{} | {}\n{} | {}{}",
        diagnostic.message,
        pad,
        file.name,
        line,
        col,
        pad,
        line,
        line_text,
        pad,
        indent,
        "^".repeat(carets)
    )
}
