use crate::{lexer::keyword::Keyword, source::span::Span};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Eof,
    Error,
    Ident,
    Int,

    LBrace,
    RBrace,
    LParen,
    RParen,
    LBracket,
    RBracket,
    Semi,
    Comma,
    Dot,
    Tilde,
    Caret,
    Tick,
    Hash,

    Colon,
    PathSep,

    Minus,
    MinusMinus,
    Arrow,
    MinusEq,
    Plus,
    PlusPlus,
    PlusEq,
    Eq,
    EqEq,
    Bang,
    BangEq,
    Lt,
    LtEq,
    Shl,
    ShlEq,
    Gt,
    GtEq,
    Shr,
    ShrEq,
    Amp,
    AmpAmp,
    AmpEq,
    Pipe,
    PipePipe,
    PipeEq,
    CaretEq,
    Star,
    Keyword(Keyword),
}

impl TokenKind {
    pub fn keyword(text: &str) -> Option<TokenKind> {
        let kind = match text {
            "uint8" => TokenKind::Keyword(Keyword::Uint8),
            "uint16" => TokenKind::Keyword(Keyword::Uint16),
            "bool" => TokenKind::Keyword(Keyword::Bool),
            "void" => TokenKind::Keyword(Keyword::Void),
            "static" => TokenKind::Keyword(Keyword::Static),
            "struct" => TokenKind::Keyword(Keyword::Struct),
            "enum" => TokenKind::Keyword(Keyword::Enum),
            "if" => TokenKind::Keyword(Keyword::If),
            "else" => TokenKind::Keyword(Keyword::Else),
            "while" => TokenKind::Keyword(Keyword::While),
            "for" => TokenKind::Keyword(Keyword::For),
            "do" => TokenKind::Keyword(Keyword::Do),
            "loop" => TokenKind::Keyword(Keyword::Loop),
            "break" => TokenKind::Keyword(Keyword::Break),
            "continue" => TokenKind::Keyword(Keyword::Continue),
            "goto" => TokenKind::Keyword(Keyword::Goto),
            "return" => TokenKind::Keyword(Keyword::Return),
            "main" => TokenKind::Keyword(Keyword::Main),
            "as" => TokenKind::Keyword(Keyword::As),
            "sizeof" => TokenKind::Keyword(Keyword::Sizeof),
            "this" => TokenKind::Keyword(Keyword::This),
            "true" => TokenKind::Keyword(Keyword::True),
            "false" => TokenKind::Keyword(Keyword::False),
            _ => return None,
        };
        Some(kind)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}
