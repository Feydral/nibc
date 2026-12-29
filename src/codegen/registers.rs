use crate::ast::expr::Expr;
use crate::ast::ops::UnaryOp;
use crate::codegen::Generator;
use crate::codegen::expr::constant;
use crate::codegen::isa::{AluOp, R0, Reg};
use crate::source::diagnostics::Diagnostic;

const LAST_DEEP_REGISTER: u8 = 4;

impl Generator<'_> {
    fn is_leaf(&self, expr: &Expr) -> bool {
        match expr {
            Expr::Var { .. }
            | Expr::Call { .. }
            | Expr::MethodCall { .. }
            | Expr::StaticCall { .. } => true,
            Expr::Cast { operand, .. } => self.is_leaf(operand),
            Expr::Unary {
                op: UnaryOp::AddrOf,
                operand,
                ..
            } => matches!(operand.as_ref(), Expr::Var { .. }),
            _ => constant(expr).is_some() || self.word_literal(expr).is_some(),
        }
    }

    pub fn is_out_of_registers(&self, expr: &Expr, reg: Reg) -> bool {
        reg.0 > LAST_DEEP_REGISTER && !self.is_leaf(expr)
    }

    pub fn relocate<T>(
        &mut self,
        reg: Reg,
        bytes: u8,
        evaluate: impl FnOnce(&mut Self, Reg) -> Result<T, Diagnostic>,
    ) -> Result<T, Diagnostic> {
        let saved = self.save(reg);
        let result = evaluate(self, Reg(1))?;
        for byte in (0..bytes).rev() {
            self.alu(AluOp::Add, Reg(reg.0 + byte), Reg(1 + byte), R0);
        }
        self.restore(&saved);
        Ok(result)
    }
}
