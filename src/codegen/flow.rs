use crate::ast::expr::Expr;
use crate::ast::ops::{BinaryOp, UnaryOp};
use crate::ast::stmt::{DoWhileStmt, ElseBranch, ForInit, ForStmt, IfStmt, LoopStmt, WhileStmt};
use crate::codegen::code::{Code, Label};
use crate::codegen::expr::{constant, has_call, literal, next};
use crate::codegen::isa::{AluOp, Flag, Instruction, R0, Reg};
use crate::codegen::{Generator, unsupported};
use crate::source::diagnostics::Diagnostic;

#[derive(Clone, Copy)]
pub struct Loop {
    pub next: Label,
    pub exit: Label,
}

fn compare(op: BinaryOp) -> Option<(Flag, bool, bool)> {
    match op {
        BinaryOp::Eq => Some((Flag::Zero, true, false)),
        BinaryOp::Ne => Some((Flag::Zero, false, false)),
        BinaryOp::Lt => Some((Flag::Carry, false, false)),
        BinaryOp::Ge => Some((Flag::Carry, true, false)),
        BinaryOp::Gt => Some((Flag::Carry, false, true)),
        BinaryOp::Le => Some((Flag::Carry, true, true)),
        _ => None,
    }
}

fn fold(op: BinaryOp, lhs: u16, rhs: u16) -> Option<bool> {
    match op {
        BinaryOp::Eq => Some(lhs == rhs),
        BinaryOp::Ne => Some(lhs != rhs),
        BinaryOp::Lt => Some(lhs < rhs),
        BinaryOp::Le => Some(lhs <= rhs),
        BinaryOp::Gt => Some(lhs > rhs),
        BinaryOp::Ge => Some(lhs >= rhs),
        _ => None,
    }
}

impl Generator<'_> {
    pub fn new_label(&mut self) -> Label {
        self.label_count += 1;
        Label(self.label_count - 1)
    }

    pub fn place(&mut self, label: Label) {
        self.code.push(Code::Label(label));
    }

    pub fn jump(&mut self, label: Label) {
        self.code.push(Code::Jump(label));
    }

    pub fn named_label(&mut self, name: &str) -> Label {
        if let Some(label) = self.labels.get(name) {
            return *label;
        }
        let label = self.new_label();
        self.labels.insert(name.to_string(), label);
        label
    }

    fn branch_flag(&mut self, flag: Flag, set: bool, target: Label) {
        if set {
            self.code.push(Code::Branch(flag, target));
            return;
        }
        let skip = self.new_label();
        self.code.push(Code::Branch(flag, skip));
        self.jump(target);
        self.place(skip);
    }

    pub fn branch(
        &mut self,
        condition: &Expr,
        target: Label,
        when: bool,
        reg: Reg,
    ) -> Result<(), Diagnostic> {
        if let Some(value) = constant(condition) {
            if (value != 0) == when {
                self.jump(target);
            }
            return Ok(());
        }
        match condition {
            Expr::Unary {
                op: UnaryOp::Not,
                operand,
                ..
            } => self.branch(operand, target, !when, reg),
            Expr::Binary {
                op: op @ (BinaryOp::And | BinaryOp::Or),
                lhs,
                rhs,
            } => {
                if (*op == BinaryOp::Or) == when {
                    self.branch(lhs, target, when, reg)?;
                    self.branch(rhs, target, when, reg)
                } else {
                    let skip = self.new_label();
                    self.branch(lhs, skip, !when, reg)?;
                    self.branch(rhs, target, when, reg)?;
                    self.place(skip);
                    Ok(())
                }
            }
            Expr::Binary { op, lhs, rhs } if compare(*op).is_some() => {
                if let (Some(lhs), Some(rhs)) = (literal(lhs), literal(rhs)) {
                    if fold(*op, lhs, rhs) == Some(when) {
                        self.jump(target);
                    }
                    return Ok(());
                }
                let (flag, set, swapped) = compare(*op).expect("guarded by the match arm");
                if self.is_wide_comparison(lhs, rhs) {
                    self.compare_words(*op, lhs, rhs, reg)?;
                    self.branch_flag(flag, set == when, target);
                    return Ok(());
                }
                if swapped && (has_call(lhs) || has_call(rhs)) {
                    self.expr(lhs, reg)?;
                    let other = next(reg, rhs)?;
                    self.expr(rhs, other)?;
                    self.emit(Instruction::Alu {
                        op: AluOp::Sub,
                        dst: R0,
                        a: other,
                        b: reg,
                    });
                    self.branch_flag(flag, set == when, target);
                    return Ok(());
                }
                let (lhs, rhs) = if swapped { (rhs, lhs) } else { (lhs, rhs) };
                match constant(rhs) {
                    Some(value) if value != 0 => {
                        self.expr(lhs, reg)?;
                        self.emit(Instruction::Adi {
                            dst: reg,
                            imm: value.wrapping_neg(),
                        });
                    }
                    _ => self.binary(AluOp::Sub, lhs, rhs, reg, R0)?,
                }
                self.branch_flag(flag, set == when, target);
                Ok(())
            }
            Expr::Var { .. }
            | Expr::Cast { .. }
            | Expr::Call { .. }
            | Expr::MethodCall { .. }
            | Expr::StaticCall { .. }
            | Expr::Index { .. }
            | Expr::Field { .. }
            | Expr::Unary {
                op: UnaryOp::Deref, ..
            } => {
                self.expr(condition, reg)?;
                if when {
                    self.emit(Instruction::Adi { dst: reg, imm: 255 });
                    self.branch_flag(Flag::Carry, true, target);
                } else {
                    self.emit(Instruction::Alu {
                        op: AluOp::Sub,
                        dst: R0,
                        a: reg,
                        b: R0,
                    });
                    self.branch_flag(Flag::Zero, true, target);
                }
                Ok(())
            }
            _ => Err(unsupported("this condition", condition.span())),
        }
    }

    pub fn materialize(&mut self, condition: &Expr, dst: Reg) -> Result<(), Diagnostic> {
        let unmet = self.new_label();
        let end = self.new_label();
        self.branch(condition, unmet, false, dst)?;
        self.emit(Instruction::Ldi { dst, imm: 1 });
        self.jump(end);
        self.place(unmet);
        self.emit(Instruction::Ldi { dst, imm: 0 });
        self.place(end);
        Ok(())
    }

    pub fn if_stmt(&mut self, stmt: &IfStmt) -> Result<(), Diagnostic> {
        let otherwise = self.new_label();
        self.branch(&stmt.condition, otherwise, false, Reg(1))?;
        self.block(&stmt.then_block.statements)?;
        let Some(else_branch) = &stmt.else_branch else {
            self.place(otherwise);
            return Ok(());
        };
        let end = self.new_label();
        self.jump(end);
        self.place(otherwise);
        match else_branch {
            ElseBranch::Block(block) => self.block(&block.statements)?,
            ElseBranch::If(stmt) => self.if_stmt(stmt)?,
        }
        self.place(end);
        Ok(())
    }

    fn loop_body(&mut self, body: &crate::ast::Block, target: Loop) -> Result<(), Diagnostic> {
        self.loops.push(target);
        self.block(&body.statements)?;
        self.loops.pop();
        Ok(())
    }

    pub fn while_stmt(&mut self, stmt: &WhileStmt) -> Result<(), Diagnostic> {
        let next = self.new_label();
        let exit = self.new_label();
        self.place(next);
        self.branch(&stmt.condition, exit, false, Reg(1))?;
        self.loop_body(&stmt.body, Loop { next, exit })?;
        self.jump(next);
        self.place(exit);
        Ok(())
    }

    pub fn do_while_stmt(&mut self, stmt: &DoWhileStmt) -> Result<(), Diagnostic> {
        let start = self.new_label();
        let next = self.new_label();
        let exit = self.new_label();
        self.place(start);
        self.loop_body(&stmt.body, Loop { next, exit })?;
        self.place(next);
        self.branch(&stmt.condition, start, true, Reg(1))?;
        self.place(exit);
        Ok(())
    }

    pub fn for_stmt(&mut self, stmt: &ForStmt) -> Result<(), Diagnostic> {
        let start = self.new_label();
        let next = self.new_label();
        let exit = self.new_label();
        self.push_scope();
        match &stmt.init {
            ForInit::VarDecl(decl) => self.var_decl(decl)?,
            ForInit::Assign(assign) => self.assign(assign)?,
        }
        self.place(start);
        self.branch(&stmt.condition, exit, false, Reg(1))?;
        self.loop_body(&stmt.body, Loop { next, exit })?;
        self.place(next);
        self.assign(&stmt.step)?;
        self.jump(start);
        self.place(exit);
        self.pop_scope();
        Ok(())
    }

    pub fn loop_stmt(&mut self, stmt: &LoopStmt) -> Result<(), Diagnostic> {
        let next = self.new_label();
        let exit = self.new_label();
        self.place(next);
        self.loop_body(&stmt.body, Loop { next, exit })?;
        self.jump(next);
        self.place(exit);
        Ok(())
    }
}
