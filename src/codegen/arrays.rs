use crate::ast::expr::Expr;
use crate::ast::ops::UnaryOp;
use crate::ast::stmt::Assign;
use crate::codegen::code::Code;
use crate::codegen::expr::next;
use crate::codegen::isa::{AluOp, Flag, Instruction, R0, Reg};
use crate::codegen::memory::Slot;
use crate::codegen::pointers::Binding;
use crate::codegen::regions::Region;
use crate::codegen::{Generator, unsupported};
use crate::source::diagnostics::Diagnostic;

const UNROLL_LIMIT: u16 = 4;

pub enum Element {
    Direct(Slot),
    Indirect(Region),
}

fn out_of_bounds(index: &Expr) -> Diagnostic {
    Diagnostic::new("this index is out of bounds", index.span())
}

impl Generator<'_> {
    pub fn element(&mut self, base: &Expr, index: &Expr, reg: Reg) -> Result<Element, Diagnostic> {
        if self.infer.infer(base).is_ptr() {
            let region = self.offset(AluOp::Add, base, index, reg, false)?;
            return Ok(Element::Indirect(region));
        }
        if let Expr::Unary {
            op: UnaryOp::Deref,
            operand,
            ..
        } = base
        {
            let ty = self.infer.infer(base);
            let len = self.infer.array(ty).map_or(0, |(_, len)| len);
            if self.word_literal(index).is_some_and(|value| value >= len) {
                return Err(out_of_bounds(index));
            }
            let region = self.offset_bytes(AluOp::Add, operand, index, reg, false)?;
            return Ok(Element::Indirect(region));
        }
        let (first, len, region) = self.array(base)?;
        if let Some(value) = self.word_literal(index) {
            if value >= len {
                return Err(out_of_bounds(index));
            }
            return Ok(Element::Direct(Slot(first.0 + value as usize)));
        }
        if self.is_wide(index) {
            self.word(index, reg)?;
        } else {
            self.expr(index, reg)?;
        }
        self.code.push(Code::AddAddress {
            dst: reg,
            slot: first,
        });
        Ok(Element::Indirect(region))
    }

    fn array(&self, base: &Expr) -> Result<(Slot, u16, Region), Diagnostic> {
        if let Expr::Var { name, .. } = base
            && let Some(Binding::Array { first, len, region }) = self.lookup(name)
        {
            return Ok((first, len, region));
        }
        Err(unsupported("this array expression", base.span()))
    }

    pub fn load_element(&mut self, base: &Expr, index: &Expr, dst: Reg) -> Result<(), Diagnostic> {
        match self.element(base, index, dst)? {
            Element::Direct(slot) => self.code.push(Code::Load { dst, slot }),
            Element::Indirect(region) => self.code.push(Code::Read {
                dst,
                a: dst,
                region,
            }),
        }
        Ok(())
    }

    pub fn element_address(
        &mut self,
        base: &Expr,
        index: &Expr,
        dst: Reg,
        with_high: bool,
    ) -> Result<Region, Diagnostic> {
        if self.infer.infer(base).is_ptr() {
            return self.offset(AluOp::Add, base, index, dst, with_high);
        }
        if let Expr::Unary {
            op: UnaryOp::Deref,
            operand,
            ..
        } = base
        {
            return self.offset_bytes(AluOp::Add, operand, index, dst, with_high);
        }
        let (first, _, region) = self.array(base)?;
        if let Element::Direct(slot) = self.element(base, index, dst)? {
            self.code.push(Code::Address {
                dst,
                slot,
                high: false,
            });
        }
        if with_high {
            let dst = next(dst, base)?;
            self.code.push(Code::Address {
                dst,
                slot: first,
                high: true,
            });
        }
        Ok(region)
    }

    pub fn assign_element(
        &mut self,
        base: &Expr,
        index: &Expr,
        assign: &Assign,
    ) -> Result<(), Diagnostic> {
        match self.element(base, index, Reg(1))? {
            Element::Indirect(region) => self.assign_through(region, assign),
            Element::Direct(slot) => {
                let value = Reg(1);
                match self.operator(assign)? {
                    Some(op) => {
                        self.code.push(Code::Load { dst: value, slot });
                        let other = Reg(2);
                        self.expr(&assign.value, other)?;
                        self.alu(op, value, value, other);
                    }
                    None => self.expr(&assign.value, value)?,
                }
                self.store(slot);
                Ok(())
            }
        }
    }

    pub fn array_init(&mut self, first: Slot, len: u16, init: &Expr) -> Result<(), Diagnostic> {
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
                    self.fill(first, len, value);
                }
            }
            _ => return Err(unsupported("copying arrays", init.span())),
        }
        Ok(())
    }

    fn fill(&mut self, first: Slot, len: u16, value: Reg) {
        let (address, end) = (Reg(2), Reg(3));
        let region = self.regions.of_variable(first);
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
