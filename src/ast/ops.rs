text_enum! {
    pub enum AssignOp {
        Set => "=",
        Add => "+=",
        Sub => "-=",
        BitAnd => "&=",
        BitOr => "|=",
        BitXor => "^=",
        Shl => "<<=",
        Shr => ">>=",
    }
}

text_enum! {
    pub enum BinaryOp {
        Add => "+",
        Sub => "-",
        Lt => "<",
        Le => "<=",
        Gt => ">",
        Ge => ">=",
        Eq => "==",
        Ne => "!=",
        And => "&&",
        Or => "||",
        BitAnd => "&",
        BitOr => "|",
        BitXor => "^",
        Shl => "<<",
        Shr => ">>",
    }
}

text_enum! {
    pub enum UnaryOp {
        Not => "!",
        BitNot => "~",
        AddrOf => "&",
        Deref => "*",
    }
}
