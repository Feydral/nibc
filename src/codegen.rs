pub mod isa;

use crate::ast::Program;
use crate::codegen::isa::Instruction;
use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;

pub fn generate(program: &Program) -> Result<Vec<Instruction>, Diagnostic> {
    let Some(main) = program
        .functions
        .iter()
        .find(|function| function.owner.is_none() && function.name == "main")
    else {
        return Err(Diagnostic::new("no 'main' function found", Span::new(0, 0))
            .with_help("add this: void main() { ... }"));
    };
    if !main.body.statements.is_empty() {
        return Err(Diagnostic::new(
            "code generation for statements is not supported yet",
            main.name_span,
        ));
    }
    Ok(vec![Instruction::Hlt])
}

pub fn assemble(instructions: &[Instruction]) -> Vec<u8> {
    instructions
        .iter()
        .flat_map(|instruction| instruction.encode().to_be_bytes())
        .collect()
}
