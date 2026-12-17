use crate::ast::{
    Assign, AssignOp, BinaryOp, Block, DoWhileStmt, ElseBranch, Expr, ForInit, ForStmt, Function,
    GotoStmt, IfStmt, Label, LoopStmt, Param, Program, ReturnStmt, Stmt, Type, UnaryOp, VarDecl,
    WhileStmt,
};
use crate::lexer::keyword::Keyword;
use crate::lexer::number::parse_int;
use crate::lexer::token::{Token, TokenKind};
use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;

pub struct Parser<'a> {
    src: &'a str,
    tokens: Vec<Token>,
    pos: usize,
    loop_depth: usize,
}

impl<'a> Parser<'a> {
    pub fn new(src: &'a str, tokens: Vec<Token>) -> Self {
        Parser {
            src,
            tokens,
            pos: 0,
            loop_depth: 0,
        }
    }

    fn peek(&self) -> Token {
        self.tokens[self.pos]
    }

    fn advance(&mut self) -> Token {
        let token = self.peek();
        if token.kind != TokenKind::Eof {
            self.pos += 1;
        }
        token
    }

    fn text(&self, token: Token) -> &'a str {
        &self.src[token.span.start..token.span.end]
    }

    fn unexpected(&self, expected: &str) -> Diagnostic {
        let token = self.peek();
        let found = if token.kind == TokenKind::Eof {
            "end of file".to_string()
        } else {
            format!("'{}'", self.text(token))
        };
        Diagnostic::new(
            format!("expected {}, found {}", expected, found),
            token.span,
        )
    }

    fn expect(&mut self, kind: TokenKind, what: &str) -> Result<Token, Diagnostic> {
        if self.peek().kind == kind {
            Ok(self.advance())
        } else {
            Err(self.unexpected(what))
        }
    }

    pub fn parse_program(&mut self) -> Result<Program, Diagnostic> {
        let mut functions = Vec::new();
        let mut main = None;
        loop {
            match self.peek().kind {
                TokenKind::Eof => break,
                TokenKind::Keyword(Keyword::Main) => {
                    let keyword = self.advance();
                    let block = self.parse_block()?;
                    if main.is_some() {
                        return Err(Diagnostic::new(
                            "'main' is defined more than once",
                            keyword.span,
                        ));
                    }
                    main = Some(block);
                }
                TokenKind::Keyword(
                    Keyword::Void | Keyword::Uint8 | Keyword::Uint16 | Keyword::Bool,
                ) => {
                    functions.push(self.parse_function()?);
                }
                _ => return Err(self.unexpected("a function or 'main'")),
            }
        }
        let Some(main) = main else {
            return Err(Diagnostic::new("program has no 'main'", self.peek().span)
                .with_help("add a 'main { ... }' block"));
        };
        Ok(Program { functions, main })
    }

    fn parse_type(&mut self, allow_void: bool) -> Result<Type, Diagnostic> {
        match self.peek().kind {
            TokenKind::Keyword(Keyword::Uint8) => {
                self.advance();
                Ok(Type::Uint8)
            }
            TokenKind::Keyword(Keyword::Uint16) => {
                self.advance();
                Ok(Type::Uint16)
            }
            TokenKind::Keyword(Keyword::Bool) => {
                self.advance();
                Ok(Type::Bool)
            }
            TokenKind::Keyword(Keyword::Void) if allow_void => {
                self.advance();
                Ok(Type::Void)
            }
            _ => Err(self.unexpected("a type")),
        }
    }

    fn parse_function(&mut self) -> Result<Function, Diagnostic> {
        let start = self.peek();
        let return_type = self.parse_type(true)?;
        let name = self.expect(TokenKind::Ident, "a function name")?;
        self.expect(TokenKind::LParen, "'('")?;
        let mut params = Vec::new();
        if self.peek().kind != TokenKind::RParen {
            loop {
                params.push(self.parse_param()?);
                if self.peek().kind != TokenKind::Comma {
                    break;
                }
                self.advance();
            }
        }
        self.expect(TokenKind::RParen, "',' or ')'")?;
        let body = self.parse_block()?;
        let end = body.span.end;
        Ok(Function {
            return_type,
            name: self.text(name).to_string(),
            name_span: name.span,
            params,
            body,
            span: Span {
                start: start.span.start,
                end,
            },
        })
    }

    fn parse_param(&mut self) -> Result<Param, Diagnostic> {
        let start = self.peek();
        let ty = self.parse_type(false)?;
        let name = self.expect(TokenKind::Ident, "a parameter name")?;
        Ok(Param {
            ty,
            name: self.text(name).to_string(),
            name_span: name.span,
            span: Span {
                start: start.span.start,
                end: name.span.end,
            },
        })
    }

    fn parse_block(&mut self) -> Result<Block, Diagnostic> {
        let open = self
            .expect(TokenKind::LBrace, "'{'")
            .map_err(|d| d.with_help("a block in curly braces is required here"))?;
        let mut statements = Vec::new();
        loop {
            match self.peek().kind {
                TokenKind::RBrace => break,
                TokenKind::Eof => return Err(self.unexpected("'}'")),
                _ => statements.push(self.parse_stmt()?),
            }
        }
        let close = self.expect(TokenKind::RBrace, "'}'")?;
        Ok(Block {
            statements,
            span: Span {
                start: open.span.start,
                end: close.span.end,
            },
        })
    }

    fn parse_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        match self.peek().kind {
            TokenKind::Keyword(Keyword::Uint8 | Keyword::Uint16 | Keyword::Bool) => {
                Ok(Stmt::VarDecl(self.parse_var_decl()?))
            }
            TokenKind::Keyword(Keyword::If) => Ok(Stmt::If(self.parse_if()?)),
            TokenKind::Keyword(Keyword::While) => Ok(Stmt::While(self.parse_while()?)),
            TokenKind::Keyword(Keyword::Do) => Ok(Stmt::DoWhile(self.parse_do_while()?)),
            TokenKind::Keyword(Keyword::For) => Ok(Stmt::For(self.parse_for()?)),
            TokenKind::Keyword(Keyword::Loop) => Ok(Stmt::Loop(self.parse_loop()?)),
            TokenKind::LBrace => Ok(Stmt::Block(self.parse_block()?)),
            TokenKind::Keyword(Keyword::Break) => self.parse_jump("break", Stmt::Break),
            TokenKind::Keyword(Keyword::Continue) => self.parse_jump("continue", Stmt::Continue),
            TokenKind::Keyword(Keyword::Return) => Ok(Stmt::Return(self.parse_return()?)),
            TokenKind::Keyword(Keyword::Goto) => Ok(Stmt::Goto(self.parse_goto()?)),
            TokenKind::Tick => Ok(Stmt::Label(self.parse_label()?)),
            TokenKind::Ident if self.is_assign_start() => Ok(Stmt::Assign(self.parse_assign()?)),
            TokenKind::Ident
            | TokenKind::Int
            | TokenKind::LParen
            | TokenKind::Bang
            | TokenKind::Tilde
            | TokenKind::Keyword(Keyword::True | Keyword::False) => self.parse_expr_stmt(),
            _ => Err(self.unexpected("a statement")),
        }
    }

    fn parse_var_decl(&mut self) -> Result<VarDecl, Diagnostic> {
        let start = self.peek();
        let ty = self.parse_type(false)?;
        let name = self.expect(TokenKind::Ident, "a variable name")?;
        self.expect(TokenKind::Eq, "'='")?;
        let init = self.parse_expr()?;
        let semi = self.expect(TokenKind::Semi, "';'")?;
        Ok(VarDecl {
            ty,
            name: self.text(name).to_string(),
            name_span: name.span,
            init,
            span: Span {
                start: start.span.start,
                end: semi.span.end,
            },
        })
    }

    fn is_assign_start(&self) -> bool {
        let next = self.tokens[self.pos + 1].kind;
        assign_op(next).is_some() || matches!(next, TokenKind::PlusPlus | TokenKind::MinusMinus)
    }

    fn parse_expr_stmt(&mut self) -> Result<Stmt, Diagnostic> {
        let expr = self.parse_expr()?;
        self.expect(TokenKind::Semi, "';'")?;
        Ok(Stmt::Expr(expr))
    }

    fn parse_assign(&mut self) -> Result<Assign, Diagnostic> {
        let mut assign = self.parse_assign_without_semi()?;
        let semi = self.expect(TokenKind::Semi, "';'")?;
        assign.span.end = semi.span.end;
        Ok(assign)
    }

    fn parse_assign_without_semi(&mut self) -> Result<Assign, Diagnostic> {
        let name = self.advance();
        let op_token = self.peek();
        let (op, value, end) = if let Some(op) = assign_op(op_token.kind) {
            self.advance();
            let value = self.parse_expr()?;
            let end = value.span().end;
            (op, value, end)
        } else if matches!(op_token.kind, TokenKind::PlusPlus | TokenKind::MinusMinus) {
            self.advance();
            let op = if op_token.kind == TokenKind::PlusPlus {
                AssignOp::Add
            } else {
                AssignOp::Sub
            };
            let one = Expr::Int {
                value: 1,
                span: op_token.span,
            };
            (op, one, op_token.span.end)
        } else {
            return Err(self.unexpected("an assignment operator, '++' or '--'"));
        };
        Ok(Assign {
            name: self.text(name).to_string(),
            name_span: name.span,
            op,
            value,
            span: Span {
                start: name.span.start,
                end,
            },
        })
    }

    fn parse_condition(&mut self, keyword: &str) -> Result<Expr, Diagnostic> {
        self.expect(TokenKind::LParen, "'('").map_err(|d| {
            d.with_help(format!(
                "the condition after '{}' must be in parentheses",
                keyword
            ))
        })?;
        let condition = self.parse_expr()?;
        self.expect(TokenKind::RParen, "')'")?;
        Ok(condition)
    }

    fn parse_if(&mut self) -> Result<IfStmt, Diagnostic> {
        let start = self.advance();
        let condition = self.parse_condition("if")?;
        let then_block = self.parse_block()?;
        let mut end = then_block.span.end;

        let else_branch = if self.peek().kind == TokenKind::Keyword(Keyword::Else) {
            self.advance();
            if self.peek().kind == TokenKind::Keyword(Keyword::If) {
                let nested = self.parse_if()?;
                end = nested.span.end;
                Some(ElseBranch::If(Box::new(nested)))
            } else {
                let block = self.parse_block()?;
                end = block.span.end;
                Some(ElseBranch::Block(block))
            }
        } else {
            None
        };

        Ok(IfStmt {
            condition,
            then_block,
            else_branch,
            span: Span {
                start: start.span.start,
                end,
            },
        })
    }

    fn parse_while(&mut self) -> Result<WhileStmt, Diagnostic> {
        let start = self.advance();
        let condition = self.parse_condition("while")?;
        let body = self.parse_loop_body()?;
        let end = body.span.end;
        Ok(WhileStmt {
            condition,
            body,
            span: Span {
                start: start.span.start,
                end,
            },
        })
    }

    fn parse_do_while(&mut self) -> Result<DoWhileStmt, Diagnostic> {
        let start = self.advance();
        let body = self.parse_loop_body()?;
        self.expect(TokenKind::Keyword(Keyword::While), "'while'")
            .map_err(|d| d.with_help("the body of a 'do' loop must be followed by 'while'"))?;
        let condition = self.parse_condition("while")?;
        let semi = self.expect(TokenKind::Semi, "';'")?;
        Ok(DoWhileStmt {
            body,
            condition,
            span: Span {
                start: start.span.start,
                end: semi.span.end,
            },
        })
    }

    fn parse_for(&mut self) -> Result<ForStmt, Diagnostic> {
        let start = self.advance();
        self.expect(TokenKind::LParen, "'('")
            .map_err(|d| d.with_help("the loop header after 'for' must be in parentheses"))?;
        let init = match self.peek().kind {
            TokenKind::Keyword(Keyword::Uint8 | Keyword::Uint16 | Keyword::Bool) => {
                ForInit::VarDecl(self.parse_var_decl()?)
            }
            TokenKind::Ident => ForInit::Assign(self.parse_assign()?),
            _ => return Err(self.unexpected("a variable declaration or an assignment")),
        };
        let condition = self.parse_expr()?;
        self.expect(TokenKind::Semi, "';'")?;
        if self.peek().kind != TokenKind::Ident {
            return Err(self.unexpected("an assignment"));
        }
        let step = self.parse_assign_without_semi()?;
        self.expect(TokenKind::RParen, "')'")?;
        let body = self.parse_loop_body()?;
        let end = body.span.end;
        Ok(ForStmt {
            init,
            condition,
            step,
            body,
            span: Span {
                start: start.span.start,
                end,
            },
        })
    }

    fn parse_loop(&mut self) -> Result<LoopStmt, Diagnostic> {
        let start = self.advance();
        let body = self.parse_loop_body()?;
        let end = body.span.end;
        Ok(LoopStmt {
            body,
            span: Span {
                start: start.span.start,
                end,
            },
        })
    }

    fn parse_loop_body(&mut self) -> Result<Block, Diagnostic> {
        self.loop_depth += 1;
        let body = self.parse_block();
        self.loop_depth -= 1;
        body
    }

    fn parse_label_name(&mut self) -> Result<(String, Span), Diagnostic> {
        let tick = self.expect(TokenKind::Tick, "a label like 'name")?;
        let name = self.expect(TokenKind::Ident, "a label name")?;
        let span = Span {
            start: tick.span.start,
            end: name.span.end,
        };
        if name.span.start != tick.span.end {
            return Err(Diagnostic::new(
                "a label name must directly follow the apostrophe",
                span,
            ));
        }
        Ok((self.text(name).to_string(), span))
    }

    fn parse_label(&mut self) -> Result<Label, Diagnostic> {
        let (name, span) = self.parse_label_name()?;
        Ok(Label { name, span })
    }

    fn parse_goto(&mut self) -> Result<GotoStmt, Diagnostic> {
        let start = self.advance();
        let (label, label_span) = self.parse_label_name()?;
        let semi = self.expect(TokenKind::Semi, "';'")?;
        Ok(GotoStmt {
            label,
            label_span,
            span: Span {
                start: start.span.start,
                end: semi.span.end,
            },
        })
    }

    fn parse_return(&mut self) -> Result<ReturnStmt, Diagnostic> {
        let start = self.advance();
        let value = if self.peek().kind == TokenKind::Semi {
            None
        } else {
            Some(self.parse_expr()?)
        };
        let semi = self.expect(TokenKind::Semi, "';'")?;
        Ok(ReturnStmt {
            value,
            span: Span {
                start: start.span.start,
                end: semi.span.end,
            },
        })
    }

    fn parse_jump(&mut self, keyword: &str, make: fn(Span) -> Stmt) -> Result<Stmt, Diagnostic> {
        let start = self.advance();
        if self.loop_depth == 0 {
            return Err(
                Diagnostic::new(format!("'{}' outside of a loop", keyword), start.span).with_help(
                    format!("'{}' can only be used inside 'while' or 'loop'", keyword),
                ),
            );
        }
        let semi = self.expect(TokenKind::Semi, "';'")?;
        Ok(make(Span {
            start: start.span.start,
            end: semi.span.end,
        }))
    }

    fn parse_expr(&mut self) -> Result<Expr, Diagnostic> {
        self.parse_or()
    }

    fn parse_or(&mut self) -> Result<Expr, Diagnostic> {
        let mut lhs = self.parse_and()?;
        while self.peek().kind == TokenKind::PipePipe {
            self.advance();
            let rhs = self.parse_and()?;
            lhs = Expr::Binary {
                op: BinaryOp::Or,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_and(&mut self) -> Result<Expr, Diagnostic> {
        let mut lhs = self.parse_equality()?;
        while self.peek().kind == TokenKind::AmpAmp {
            self.advance();
            let rhs = self.parse_equality()?;
            lhs = Expr::Binary {
                op: BinaryOp::And,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_equality(&mut self) -> Result<Expr, Diagnostic> {
        let lhs = self.parse_relational()?;
        let op = match self.peek().kind {
            TokenKind::EqEq => BinaryOp::Eq,
            TokenKind::BangEq => BinaryOp::Ne,
            _ => return Ok(lhs),
        };
        self.advance();
        let rhs = self.parse_relational()?;
        Ok(Expr::Binary {
            op,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        })
    }

    fn parse_relational(&mut self) -> Result<Expr, Diagnostic> {
        let lhs = self.parse_bit_or()?;
        let op = match self.peek().kind {
            TokenKind::Lt => BinaryOp::Lt,
            TokenKind::LtEq => BinaryOp::Le,
            TokenKind::Gt => BinaryOp::Gt,
            TokenKind::GtEq => BinaryOp::Ge,
            _ => return Ok(lhs),
        };
        self.advance();
        let rhs = self.parse_bit_or()?;
        Ok(Expr::Binary {
            op,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        })
    }

    fn parse_binary_level(
        &mut self,
        next: fn(&mut Self) -> Result<Expr, Diagnostic>,
        ops: &[(TokenKind, BinaryOp)],
    ) -> Result<Expr, Diagnostic> {
        let mut lhs = next(self)?;
        loop {
            let kind = self.peek().kind;
            let Some(&(_, op)) = ops.iter().find(|(k, _)| *k == kind) else {
                break;
            };
            self.advance();
            let rhs = next(self)?;
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_bit_or(&mut self) -> Result<Expr, Diagnostic> {
        self.parse_binary_level(Self::parse_bit_xor, &[(TokenKind::Pipe, BinaryOp::BitOr)])
    }

    fn parse_bit_xor(&mut self) -> Result<Expr, Diagnostic> {
        self.parse_binary_level(Self::parse_bit_and, &[(TokenKind::Caret, BinaryOp::BitXor)])
    }

    fn parse_bit_and(&mut self) -> Result<Expr, Diagnostic> {
        self.parse_binary_level(Self::parse_shift, &[(TokenKind::Amp, BinaryOp::BitAnd)])
    }

    fn parse_shift(&mut self) -> Result<Expr, Diagnostic> {
        self.parse_binary_level(
            Self::parse_additive,
            &[
                (TokenKind::Shl, BinaryOp::Shl),
                (TokenKind::Shr, BinaryOp::Shr),
            ],
        )
    }

    fn parse_additive(&mut self) -> Result<Expr, Diagnostic> {
        let mut lhs = self.parse_cast()?;
        loop {
            let op = match self.peek().kind {
                TokenKind::Plus => BinaryOp::Add,
                TokenKind::Minus => BinaryOp::Sub,
                _ => break,
            };
            self.advance();
            let rhs = self.parse_cast()?;
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_cast(&mut self) -> Result<Expr, Diagnostic> {
        let mut expr = self.parse_unary()?;
        while self.peek().kind == TokenKind::Keyword(Keyword::As) {
            self.advance();
            let ty = self.parse_type(false)?;
            let end = self.tokens[self.pos - 1].span.end;
            expr = Expr::Cast {
                span: Span {
                    start: expr.span().start,
                    end,
                },
                operand: Box::new(expr),
                ty,
            };
        }
        Ok(expr)
    }

    fn parse_unary(&mut self) -> Result<Expr, Diagnostic> {
        let token = self.peek();
        let op = match token.kind {
            TokenKind::Bang => UnaryOp::Not,
            TokenKind::Tilde => UnaryOp::BitNot,
            _ => return self.parse_primary(),
        };
        self.advance();
        let operand = self.parse_unary()?;
        let span = Span {
            start: token.span.start,
            end: operand.span().end,
        };
        Ok(Expr::Unary {
            op,
            operand: Box::new(operand),
            span,
        })
    }

    fn parse_call(&mut self, name: Token) -> Result<Expr, Diagnostic> {
        self.advance();
        let mut args = Vec::new();
        if self.peek().kind != TokenKind::RParen {
            loop {
                args.push(self.parse_expr()?);
                if self.peek().kind != TokenKind::Comma {
                    break;
                }
                self.advance();
            }
        }
        let close = self.expect(TokenKind::RParen, "',' or ')'")?;
        Ok(Expr::Call {
            name: self.text(name).to_string(),
            name_span: name.span,
            args,
            span: Span {
                start: name.span.start,
                end: close.span.end,
            },
        })
    }

    fn parse_primary(&mut self) -> Result<Expr, Diagnostic> {
        let token = self.peek();
        match token.kind {
            TokenKind::Keyword(Keyword::True | Keyword::False) => {
                self.advance();
                Ok(Expr::Bool {
                    value: token.kind == TokenKind::Keyword(Keyword::True),
                    span: token.span,
                })
            }
            TokenKind::Int => {
                self.advance();
                let value = parse_int(self.text(token))
                    .map_err(|_| Diagnostic::new("invalid integer literal", token.span))?;
                Ok(Expr::Int {
                    value,
                    span: token.span,
                })
            }
            TokenKind::Ident => {
                self.advance();
                if self.peek().kind == TokenKind::LParen {
                    return self.parse_call(token);
                }
                Ok(Expr::Var {
                    name: self.text(token).to_string(),
                    span: token.span,
                })
            }
            TokenKind::LParen => {
                self.advance();
                let inner = self.parse_expr()?;
                self.expect(TokenKind::RParen, "')'")?;
                Ok(inner)
            }
            _ => Err(self.unexpected("an expression")),
        }
    }
}

fn assign_op(kind: TokenKind) -> Option<AssignOp> {
    let op = match kind {
        TokenKind::Eq => AssignOp::Set,
        TokenKind::PlusEq => AssignOp::Add,
        TokenKind::MinusEq => AssignOp::Sub,
        TokenKind::AmpEq => AssignOp::BitAnd,
        TokenKind::PipeEq => AssignOp::BitOr,
        TokenKind::CaretEq => AssignOp::BitXor,
        TokenKind::ShlEq => AssignOp::Shl,
        TokenKind::ShrEq => AssignOp::Shr,
        _ => return None,
    };
    Some(op)
}