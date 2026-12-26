use crate::source::SourceFile;
use crate::source::span::Span;

const ERROR: &str = "1;91";
const WARNING: &str = "1;93";
const HELP: &str = "1;96";
const LINE: &str = if cfg!(windows) { "1;96" } else { "1;94" };
const MESSAGE: &str = if cfg!(windows) { "1;97" } else { "1" };

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub message: String,
    pub span: Span,
    pub help: Option<String>,
    pub warning: bool,
}

impl Diagnostic {
    pub fn new(message: impl Into<String>, span: Span) -> Self {
        Diagnostic {
            message: message.into(),
            span,
            help: None,
            warning: false,
        }
    }

    pub fn warning(message: impl Into<String>, span: Span) -> Self {
        Diagnostic {
            warning: true,
            ..Diagnostic::new(message, span)
        }
    }

    pub fn with_help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }
}

fn paint(text: &str, style: &str, color: bool) -> String {
    if color {
        format!("\x1b[{}m{}\x1b[0m", style, text)
    } else {
        text.to_string()
    }
}

pub fn render(file: &SourceFile, diagnostic: &Diagnostic, color: bool) -> String {
    let (line, col) = file.line_col(diagnostic.span.start);
    let line_text = file.line_text(line);
    let (name, source_line) = file.location(line);
    let pad = " ".repeat(source_line.to_string().len());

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

    let bar = paint("|", LINE, color);
    let (severity, style) = if diagnostic.warning {
        ("warning", WARNING)
    } else {
        ("error", ERROR)
    };

    let mut out = String::new();
    out.push_str(&format!(
        "{}{}\n",
        paint(severity, style, color),
        paint(&format!(": {}", diagnostic.message), MESSAGE, color)
    ));
    out.push_str(&format!(
        "{}{} {}:{}:{}\n",
        pad,
        paint("-->", LINE, color),
        name,
        source_line,
        col
    ));
    out.push_str(&format!("{} {}\n", pad, bar));
    out.push_str(&format!(
        "{} {} {}\n",
        paint(&source_line.to_string(), LINE, color),
        bar,
        line_text
    ));
    out.push_str(&format!(
        "{} {} {}{}",
        pad,
        bar,
        indent,
        paint(&"^".repeat(carets), style, color)
    ));

    if let Some(help) = &diagnostic.help {
        out.push_str(&format!("\n{} {}", pad, bar));
        out.push_str(&format!(
            "\n{} {} {}{}",
            pad,
            paint("=", LINE, color),
            paint("help", HELP, color),
            paint(&format!(": {}", help), MESSAGE, color)
        ));
    }

    out
}
