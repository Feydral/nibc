use crate::text_enum::text_enum;

text_enum! {
    pub enum Keyword {
        Uint8 => "uint8",
        Uint16 => "uint16",
        Bool => "bool",
        Void => "void",
        Static => "static",
        Struct => "struct",
        Enum => "enum",
        If => "if",
        Else => "else",
        While => "while",
        For => "for",
        Do => "do",
        Loop => "loop",
        Break => "break",
        Continue => "continue",
        Goto => "goto",
        Return => "return",
        Main => "main",
        As => "as",
        Sizeof => "sizeof",
        This => "this",
        True => "true",
        False => "false",
    }
}
