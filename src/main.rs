use nibc::lexer::tokenize;

fn main() {
    let inputs = [
        "",
        "   \n  ",
        "{ };",
        "// a\n{ // b\n}",
        "{ // no newline at end",
        "{ @ }",
    ];
    for input in inputs {
        println!("{:?}", input);
        for token in tokenize(input) {
            println!(
                "  {:?} {}..{}",
                token.kind, token.span.start, token.span.end
            );
        }
    }
}
