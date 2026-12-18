use crate::ast::Block;
use crate::ast::stmt::{ElseBranch, IfStmt, Stmt};
use crate::semantics::Checker;
use crate::source::diagnostics::Diagnostic;

impl Checker {
    pub(super) fn start_labels(&mut self, body: &Block) {
        self.labels.clear();
        self.collect_labels(body);
    }

    fn collect_labels(&mut self, block: &Block) {
        for stmt in &block.statements {
            match stmt {
                Stmt::Label(label) => {
                    if !self.labels.insert(label.name.clone()) {
                        self.diagnostics.push(
                            Diagnostic::new(
                                format!(
                                    "label '{}' is already declared in this function",
                                    label.name
                                ),
                                label.span,
                            )
                            .with_help("use a different name"),
                        );
                    }
                }
                Stmt::Block(inner) => self.collect_labels(inner),
                Stmt::If(if_stmt) => self.collect_if_labels(if_stmt),
                Stmt::While(while_stmt) => self.collect_labels(&while_stmt.body),
                Stmt::DoWhile(do_while) => self.collect_labels(&do_while.body),
                Stmt::For(for_stmt) => self.collect_labels(&for_stmt.body),
                Stmt::Loop(loop_stmt) => self.collect_labels(&loop_stmt.body),
                _ => {}
            }
        }
    }

    fn collect_if_labels(&mut self, if_stmt: &IfStmt) {
        self.collect_labels(&if_stmt.then_block);
        match &if_stmt.else_branch {
            Some(ElseBranch::Block(block)) => self.collect_labels(block),
            Some(ElseBranch::If(nested)) => self.collect_if_labels(nested),
            None => {}
        }
    }
}
