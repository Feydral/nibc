use crate::ast::Block;
use crate::ast::stmt::{ElseBranch, IfStmt, Stmt};

#[derive(Clone, Copy)]
struct Flow {
    falls: bool,
    breaks: bool,
    continues: bool,
}

const FALLS: Flow = Flow {
    falls: true,
    breaks: false,
    continues: false,
};

const STOPS: Flow = Flow {
    falls: false,
    breaks: false,
    continues: false,
};

pub fn falls_through(block: &Block) -> bool {
    block_flow(block).falls
}

fn block_flow(block: &Block) -> Flow {
    let mut flow = FALLS;
    for stmt in &block.statements {
        if !flow.falls && !has_label(stmt) {
            continue;
        }
        let next = stmt_flow(stmt);
        flow.breaks |= next.breaks;
        flow.continues |= next.continues;
        flow.falls = next.falls;
    }
    flow
}

fn stmt_flow(stmt: &Stmt) -> Flow {
    match stmt {
        Stmt::Return(_) | Stmt::Goto(_) => STOPS,
        Stmt::Break(_) => Flow {
            breaks: true,
            ..STOPS
        },
        Stmt::Continue(_) => Flow {
            continues: true,
            ..STOPS
        },
        Stmt::If(if_stmt) => if_flow(if_stmt),
        Stmt::Block(block) => block_flow(block),
        Stmt::Loop(loop_stmt) => Flow {
            falls: block_flow(&loop_stmt.body).breaks,
            ..STOPS
        },
        Stmt::DoWhile(do_while) => {
            let body = block_flow(&do_while.body);
            Flow {
                falls: body.falls || body.breaks || body.continues,
                ..STOPS
            }
        }
        _ => FALLS,
    }
}

fn if_flow(if_stmt: &IfStmt) -> Flow {
    let then_flow = block_flow(&if_stmt.then_block);
    let else_flow = match &if_stmt.else_branch {
        Some(ElseBranch::Block(block)) => block_flow(block),
        Some(ElseBranch::If(nested)) => if_flow(nested),
        None => FALLS,
    };
    Flow {
        falls: then_flow.falls || else_flow.falls,
        breaks: then_flow.breaks || else_flow.breaks,
        continues: then_flow.continues || else_flow.continues,
    }
}

fn has_label(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Label(_) => true,
        Stmt::Block(block) => block_has_label(block),
        Stmt::If(if_stmt) => if_has_label(if_stmt),
        Stmt::While(while_stmt) => block_has_label(&while_stmt.body),
        Stmt::DoWhile(do_while) => block_has_label(&do_while.body),
        Stmt::For(for_stmt) => block_has_label(&for_stmt.body),
        Stmt::Loop(loop_stmt) => block_has_label(&loop_stmt.body),
        _ => false,
    }
}

fn block_has_label(block: &Block) -> bool {
    block.statements.iter().any(has_label)
}

fn if_has_label(if_stmt: &IfStmt) -> bool {
    block_has_label(&if_stmt.then_block)
        || match &if_stmt.else_branch {
            Some(ElseBranch::Block(block)) => block_has_label(block),
            Some(ElseBranch::If(nested)) => if_has_label(nested),
            None => false,
        }
}
