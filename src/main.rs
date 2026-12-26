use std::io::{self, IsTerminal};
use std::path::Path;
use std::process::exit;
use std::rc::Rc;
use std::{env, fs};

use nibc::codegen;
use nibc::lexer::tokenize;
use nibc::parser::Parser;
use nibc::preprocessor::preprocess;
use nibc::semantics;
use nibc::source::SourceFile;
use nibc::source::diagnostics::{Diagnostic, render};

fn use_color() -> bool {
    io::stderr().is_terminal() && env::var_os("NO_COLOR").is_none()
}

fn report(file: &SourceFile, diagnostics: &[Diagnostic]) -> ! {
    let color = use_color();
    for diagnostic in diagnostics {
        eprintln!("{}\n", render(file, diagnostic, color));
    }
    exit(1);
}

fn write_binary(path: &Path, bytes: &[u8]) {
    if let Err(err) = fs::write(path, bytes) {
        eprintln!("error: cannot write '{}': {}", path.display(), err);
        exit(1);
    }
}

fn main() {
    let Some(path) = env::args().nth(1) else {
        eprintln!("usage: nibc <file>");
        exit(1);
    };

    let output = Path::new(&path).with_extension("bin");

    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) => {
            eprintln!("error: cannot read '{}': {}", path, err);
            exit(1);
        }
    };

    let file = match preprocess(Rc::new(SourceFile::new(path, text))) {
        Ok(file) => file,
        Err(reports) => {
            let color = use_color();
            for entry in reports {
                eprintln!("{}\n", render(&entry.file, &entry.diagnostic, color));
            }
            exit(1);
        }
    };
    let (tokens, diagnostics) = tokenize(&file.text);
    if !diagnostics.is_empty() {
        report(&file, &diagnostics);
    }

    let mut parser = Parser::new(&file.text, tokens);
    match parser.parse_program() {
        Ok(program) => {
            let analysis = match semantics::check(&program) {
                Ok(analysis) => analysis,
                Err(diagnostics) => report(&file, &diagnostics),
            };
            match codegen::generate(&program, &analysis) {
                Ok(result) => {
                    for warning in &result.warnings {
                        eprintln!("{}\n", render(&file, warning, use_color()));
                    }
                    write_binary(&output, &codegen::assemble(&result.instructions));
                }
                Err(diagnostic) => report(&file, &[diagnostic]),
            }
        }
        Err(diagnostic) => report(&file, &[diagnostic]),
    }
}
