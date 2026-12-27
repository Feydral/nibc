use crate::ast::expr::Expr;
use crate::codegen::code::Code;
use crate::codegen::isa::{AluOp, Flag, Instruction, R0, Reg};
use crate::codegen::memory::Slot;
use crate::codegen::{Generator, unsupported};
use crate::source::diagnostics::Diagnostic;

const UNROLL_LIMIT: u16 = 4;

impl Generator<'_> {
    pub fn array_init(
        &mut self,
        owner: Slot,
        offset: u16,
        len: u16,
        init: &Expr,
    ) -> Result<(), Diagnostic> {
        let first = Slot(owner.0 + offset as usize);
        let value = Reg(1);
        match init {
            Expr::ArrayLit { elems, .. } => {
                for (index, elem) in elems.iter().enumerate() {
                    self.expr(elem, value)?;
                    self.store(Slot(first.0 + index));
                }
            }
            Expr::ArrayRepeat { value: elem, .. } => {
                self.expr(elem, value)?;
                if len <= UNROLL_LIMIT {
                    for index in 0..len as usize {
                        self.store(Slot(first.0 + index));
                    }
                } else {
                    self.fill(owner, first, len, value);
                }
            }
            _ => return Err(unsupported("copying arrays", init.span())),
        }
        Ok(())
    }

    fn fill(&mut self, owner: Slot, first: Slot, len: u16, value: Reg) {
        let (address, end) = (Reg(2), Reg(3));
        let region = self.regions.of_variable(owner);
        for dst in [address, end] {
            self.code.push(Code::Address {
                dst,
                slot: first,
                high: false,
            });
        }
        self.emit(Instruction::Adi {
            dst: end,
            imm: len as u8,
        });
        let repeat = self.new_label();
        let done = self.new_label();
        self.place(repeat);
        self.code.push(Code::Write {
            src: value,
            a: address,
            region,
            offset: 0,
        });
        self.emit(Instruction::Adi {
            dst: address,
            imm: 1,
        });
        self.alu(AluOp::Sub, R0, address, end);
        self.code.push(Code::Branch(Flag::Zero, done));
        self.jump(repeat);
        self.place(done);
    }
}
