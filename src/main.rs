use nibc::lexer::tokenize;

fn main() {
    let inputs = [
        "{ } ( ) [ ] ; , . ~ ^ ' # *",
        ": ::",
        "a->b x-- a - -b",
        "- -- -> -= + ++ += = == ! != < <= << > >= >> & && | || *",
        "a<<b<c<=d",
        "byte bytes uint8 uint16 _x foo_1 loop main self",
        "255 0b0000_0011 0xFF 1_000 0b 0x",
        "uint8 x = 0xFF + 1; // done",
        "'found / @",
    ];
    for input in inputs {
        println!("{:?}", input);
        for token in tokenize(input) {
            println!(
                "  {:?} {}..{} {:?}",
                token.kind,
                token.span.start,
                token.span.end,
                &input[token.span.start..token.span.end]
            );
        }
    }
}
