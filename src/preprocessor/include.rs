use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;

const HELP: &str = "write it like this: #include <path/to/lib.nib>";

pub struct Target<'a> {
    pub path: &'a str,
    pub span: Span,
}

pub fn parse(
    content: &str,
    line_offset: usize,
    indent: usize,
    rest_pos: usize,
) -> Result<Target<'_>, Diagnostic> {
    let directive = Span::new(line_offset + indent, line_offset + rest_pos);
    let rest = content[rest_pos..].trim_start();
    let start = content.len() - rest.len();
    let Some((path, tail)) = rest
        .strip_prefix('<')
        .and_then(|inner| inner.split_once('>'))
        .filter(|(path, _)| !path.trim().is_empty())
    else {
        return Err(
            Diagnostic::new("expected a path in '<...>' after #include", directive).with_help(HELP),
        );
    };

    let end = start + path.len() + 2;
    let extra = tail.trim();
    if !extra.is_empty() && !extra.starts_with("//") {
        let extra_start = line_offset + end + (tail.len() - tail.trim_start().len());
        return Err(Diagnostic::new(
            "unexpected text after #include <...>",
            Span::new(extra_start, extra_start + extra.len()),
        )
        .with_help(HELP));
    }

    Ok(Target {
        path: path.trim(),
        span: Span::new(line_offset + start, line_offset + end),
    })
}
