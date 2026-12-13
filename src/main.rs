use std::io::{self, IsTerminal};
use std::process::exit;
use std::{env, fs};

use nibc::diagnostics::render;
use nibc::lexer::number::parse_int;
use nibc::lexer::token::TokenKind;
use nibc::lexer::tokenize;
use nibc::source::SourceFile;

fn use_color() -> bool {
    io::stderr().is_terminal() && env::var_os("NO_COLOR").is_none()
}

fn main() {
    let Some(path) = env::args().nth(1) else {
        eprintln!("usage: nibc <file>");
        exit(1);
    };

    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) => {
            eprintln!("error: cannot read '{}': {}", path, err);
            exit(1);
        }
    };

    let file = SourceFile::new(path, text);
    let (tokens, diagnostics) = tokenize(&file.text);

    if !diagnostics.is_empty() {
        let color = use_color();
        for diagnostic in &diagnostics {
            eprintln!("{}\n", render(&file, diagnostic, color));
        }
        exit(1);
    }

    for token in tokens {
        let text = &file.text[token.span.start..token.span.end];
        if token.kind == TokenKind::Int {
            println!(
                "{:?} {}..{} {:?} = {:?}",
                token.kind,
                token.span.start,
                token.span.end,
                text,
                parse_int(text)
            );
        } else {
            println!(
                "{:?} {}..{} {:?}",
                token.kind, token.span.start, token.span.end, text
            );
        }
    }
}
