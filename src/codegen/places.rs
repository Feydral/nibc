use crate::ast::Type;
use crate::ast::expr::Expr;
use crate::ast::ops::{AssignOp, UnaryOp};
use crate::ast::stmt::Assign;
use crate::codegen::code::Code;
use crate::codegen::expr::{has_call, next};
use crate::codegen::isa::{AluOp, Instruction, Reg};
use crate::codegen::memory::Slot;
use crate::codegen::pointers::Binding;
use crate::codegen::regions::Region;
use crate::codegen::words::{Pair, pair};
use crate::codegen::{Generator, unsupported};
use crate::semantics::ty::Ty;
use crate::source::diagnostics::Diagnostic;
use crate::source::span::Span;

const OFFSETS: u16 = 16;

#[derive(Clone, Copy)]
pub enum Base {
    Direct(Slot),
    Indirect(Reg, Region),
}

#[derive(Clone, Copy)]
pub struct Place {
    pub base: Base,
    pub offset: u16,
}

impl Place {
    pub fn direct(slot: Slot) -> Place {
        Place {
            base: Base::Direct(slot),
            offset: 0,
        }
    }

    pub fn at(self, offset: u16) -> Place {
        Place {
            base: self.base,
            offset: self.offset + offset,
        }
    }
}

impl Generator<'_> {
    pub fn locate_place(&mut self, expr: &Expr, reg: Reg) -> Result<Place, Diagnostic> {
        match expr {
            Expr::Var { name, span } => match self.lookup(name) {
                Some(Binding::Byte(slot)) => Ok(Place::direct(slot)),
                Some(Binding::Word { low, .. } | Binding::Pointer { low, .. }) => {
                    Ok(Place::direct(low))
                }
                Some(Binding::Array { first, .. } | Binding::Struct { first }) => {
                    Ok(Place::direct(first))
                }
                _ => Err(unsupported("this address", *span)),
            },
            Expr::Field { base, name, .. } => {
                let ty = self.infer.infer(base);
                let Some((offset, _, _)) = self.infer.field(ty, name) else {
                    return Err(unsupported("this field access", expr.span()));
                };
                Ok(self.locate_place(base, reg)?.at(offset))
            }
            Expr::Unary {
                op: UnaryOp::Deref,
                operand,
                ..
            } => {
                let region = self.pointer(operand, reg, false)?;
                Ok(Place {
                    base: Base::Indirect(reg, region),
                    offset: 0,
                })
            }
            Expr::Index { base, index, .. } => self.element(base, index, reg),
            Expr::Call { .. } | Expr::MethodCall { .. } | Expr::StaticCall { .. } => {
                let ty = self.infer.infer(expr);
                if !ty.is_aggregate() {
                    return Err(unsupported("this expression", expr.span()));
                }
                let id = self.call(expr, reg)?;
                Ok(Place::direct(self.return_block(id, ty)))
            }
            _ => Err(unsupported("this expression", expr.span())),
        }
    }

    fn element(&mut self, base: &Expr, index: &Expr, reg: Reg) -> Result<Place, Diagnostic> {
        let ty = self.infer.infer(base);
        if ty.is_ptr() {
            let region = self.offset(AluOp::Add, base, index, reg, false)?;
            return Ok(Place {
                base: Base::Indirect(reg, region),
                offset: 0,
            });
        }
        let Some((elem, len)) = self.infer.array(ty) else {
            return Err(unsupported("this array expression", base.span()));
        };
        let size = self.infer.size_of(elem);
        let constant = self.word_literal(index);
        if constant.is_some_and(|value| value >= len) {
            return Err(Diagnostic::new("this index is out of bounds", index.span()));
        }
        let place = self.locate_place(base, reg)?;
        if let Some(value) = constant {
            return Ok(place.at(value * size));
        }
        let used = match place.base {
            Base::Direct(_) => reg,
            Base::Indirect(..) => next(reg, index)?,
        };
        if self.is_wide(index) {
            self.word(index, used)?;
        } else {
            self.expr(index, used)?;
        }
        if size != 1 {
            self.scale(used, size as u8, index)?;
        }
        match place.base {
            Base::Direct(first) => {
                self.code.push(Code::AddAddress {
                    dst: reg,
                    slot: Slot(first.0 + place.offset as usize),
                });
                let region = self.regions.of_variable(first);
                Ok(Place {
                    base: Base::Indirect(reg, region),
                    offset: 0,
                })
            }
            Base::Indirect(..) => {
                self.alu(AluOp::Add, reg, reg, used);
                Ok(place)
            }
        }
    }

    pub fn reach(&mut self, place: Place, size: u16) -> Place {
        match place.base {
            Base::Indirect(reg, _) if place.offset + size > OFFSETS => {
                self.emit(Instruction::Adi {
                    dst: reg,
                    imm: place.offset as u8,
                });
                Place { offset: 0, ..place }
            }
            _ => place,
        }
    }

    pub fn load_byte(&mut self, place: Place, dst: Reg) {
        match place.base {
            Base::Direct(first) => self.code.push(Code::Load {
                dst,
                slot: Slot(first.0 + place.offset as usize),
            }),
            Base::Indirect(a, region) => self.code.push(Code::Read {
                dst,
                a,
                region,
                offset: place.offset as u8,
            }),
        }
    }

    pub fn store_byte(&mut self, place: Place, src: Reg, scratch: Reg) {
        match place.base {
            Base::Direct(first) => self.code.push(Code::Store {
                src,
                slot: Slot(first.0 + place.offset as usize),
                scratch,
            }),
            Base::Indirect(a, region) => self.code.push(Code::Write {
                src,
                a,
                region,
                offset: place.offset as u8,
            }),
        }
    }

    pub fn load_place(&mut self, expr: &Expr, dst: Reg) -> Result<(), Diagnostic> {
        if self.infer.size_of(self.infer.infer(expr)) != 1 {
            return Err(unsupported("using a whole array or struct", expr.span()));
        }
        let place = self.locate_place(expr, dst)?;
        let place = self.reach(place, 1);
        self.load_byte(place, dst);
        Ok(())
    }

    pub fn load_word_place(&mut self, expr: &Expr, dst: Pair) -> Result<(), Diagnostic> {
        let place = self.locate_place(expr, dst.low)?;
        let place = self.reach(place, 2);
        self.load_byte(place.at(1), dst.high);
        self.load_byte(place, dst.low);
        Ok(())
    }

    fn store_value(&mut self, place: Place, ty: Ty, value: &Expr) -> Result<(), Diagnostic> {
        if ty.is_ptr() {
            let source = self.pointer(value, Reg(1), true)?;
            let region = self.stored_region(ty);
            self.unify(region, source, value.span())?;
            self.store_byte(place, Reg(1), Reg(3));
            self.store_byte(place.at(1), Reg(2), Reg(3));
        } else if ty == Ty::Uint16 {
            self.word(value, Reg(1))?;
            self.store_byte(place, Reg(1), Reg(3));
            self.store_byte(place.at(1), Reg(2), Reg(3));
        } else if ty.is_aggregate() {
            self.initialize(place, ty, value)?;
        } else {
            self.expr(value, Reg(1))?;
            self.store_byte(place, Reg(1), Reg(3));
        }
        Ok(())
    }

    pub fn initialize(&mut self, target: Place, ty: Ty, value: &Expr) -> Result<(), Diagnostic> {
        match value {
            Expr::Struct { fields, .. } => {
                for field in fields {
                    let Some((offset, field_ty, _)) = self.infer.field(ty, &field.name) else {
                        return Err(unsupported("this field", field.name_span));
                    };
                    self.store_value(target.at(offset), field_ty, &field.value)?;
                }
            }
            Expr::ArrayLit { .. } | Expr::ArrayRepeat { .. } => {
                let Some((elem, len)) = self.infer.array(ty) else {
                    return Err(unsupported("this initializer", value.span()));
                };
                let size = self.infer.size_of(elem);
                let bytes = matches!(elem, Ty::Uint8 | Ty::Bool);
                if let (true, Base::Direct(first)) = (bytes, target.base) {
                    return self.array_init(first, target.offset, len, value);
                }
                if let Expr::ArrayLit { elems, .. } = value {
                    for (index, item) in (0..).zip(elems) {
                        self.store_value(target.at(index * size), elem, item)?;
                    }
                } else if let Expr::ArrayRepeat { value: item, .. } = value {
                    self.store_value(target, elem, item)?;
                    for index in 1..len {
                        self.copy(target, target.at(index * size), size);
                    }
                }
            }
            _ => {
                if !ty.is_aggregate() {
                    return Err(unsupported("this initializer", value.span()));
                }
                let source = self.locate_place(value, Reg(2))?;
                self.copy(source, target, self.infer.size_of(ty));
            }
        }
        Ok(())
    }

    pub fn copy(&mut self, mut from: Place, mut to: Place, size: u16) {
        let value = Reg(3);
        for _ in 0..size {
            from = self.reach(from, 1);
            to = self.reach(to, 1);
            self.load_byte(from, value);
            self.store_byte(to, value, Reg(4));
            from = from.at(1);
            to = to.at(1);
        }
    }

    pub fn assign_place(&mut self, assign: &Assign) -> Result<(), Diagnostic> {
        let target = &assign.target;
        let ty = self.infer.infer(target);
        let size = self.infer.size_of(ty);
        if ty.is_aggregate() {
            return self.assign_aggregate(ty, assign);
        }
        let place = self.locate_place(target, Reg(1))?;
        let place = self.reach(place, size);
        let op = self.operator(assign)?;
        if size == 1 {
            let value = Reg(2);
            match op {
                Some(op) => {
                    self.load_byte(place, value);
                    self.expr(&assign.value, Reg(3))?;
                    self.alu(op, value, value, Reg(3));
                }
                None => self.expr(&assign.value, value)?,
            }
            self.store_byte(place, value, Reg(3));
            return Ok(());
        }
        let value = pair(Reg(2), target)?;
        if ty.is_ptr()
            && let Some(op) = op
        {
            self.load_byte(place, value.low);
            self.load_byte(place.at(1), value.high);
            self.advance_pointer(op, target, &assign.value, value, Reg(4))?;
        } else if ty.is_ptr() {
            let source = self.pointer(&assign.value, value.low, true)?;
            let region = self.stored_region(ty);
            self.unify(region, source, assign.span)?;
        } else if let Some(op) = op {
            self.load_byte(place, value.low);
            self.load_byte(place.at(1), value.high);
            let other = pair(Reg(4), &assign.value)?;
            self.word(&assign.value, other.low)?;
            self.combine(op, value, other, value);
        } else {
            self.word(&assign.value, value.low)?;
        }
        self.store_byte(place, value.low, Reg(6));
        self.store_byte(place.at(1), value.high, Reg(6));
        Ok(())
    }

    pub fn assign_once(&mut self, assign: &Assign) -> Result<(), Diagnostic> {
        let ty = self.infer.infer(&assign.target);
        let size = self.infer.size_of(ty);
        let (value_type, size) = match ty {
            Ty::Uint16 => (Type::Uint16, size),
            _ => (Type::Uint8, 1),
        };
        let place = self.locate_place(&assign.target, Reg(1))?;
        let place = self.reach(place, size);
        let address = match place.base {
            Base::Indirect(reg, _) => Some((reg, self.slots.add())),
            Base::Direct(_) => None,
        };
        if let Some((src, slot)) = address {
            self.code.push(Code::Store {
                src,
                slot,
                scratch: Reg(2),
            });
        }
        self.push_scope();
        let name = "$value".to_string();
        let target = Expr::Var {
            name: name.clone(),
            span: assign.target.span(),
        };
        self.declare(&name, &value_type);
        let copy = self.locate_place(&target, Reg(4))?;
        for byte in 0..size {
            self.load_byte(place.at(byte), Reg(2));
            self.store_byte(copy.at(byte), Reg(2), Reg(3));
        }
        self.assign(&Assign {
            target,
            ..assign.clone()
        })?;
        if let Some((dst, slot)) = address {
            self.code.push(Code::Load { dst, slot });
        }
        for byte in 0..size {
            self.load_byte(copy.at(byte), Reg(2));
            self.store_byte(place.at(byte), Reg(2), Reg(3));
        }
        self.pop_scope();
        Ok(())
    }

    fn assign_aggregate(&mut self, ty: Ty, assign: &Assign) -> Result<(), Diagnostic> {
        if assign.op != AssignOp::Set {
            return Err(unsupported("this operator", assign.span));
        }
        let size = self.infer.size_of(ty);
        let buffered = has_call(&assign.value)
            || matches!(
                assign.value,
                Expr::Struct { .. } | Expr::ArrayLit { .. } | Expr::ArrayRepeat { .. }
            );
        let source = if buffered {
            let temporary = self.slots.add_block(size as usize);
            self.regions.of_variable(temporary);
            self.initialize(Place::direct(temporary), ty, &assign.value)?;
            Some(Place::direct(temporary))
        } else {
            None
        };
        let to = self.locate_place(&assign.target, Reg(1))?;
        let from = match source {
            Some(place) => place,
            None => self.locate_place(&assign.value, Reg(2))?,
        };
        self.copy(from, to, size);
        Ok(())
    }

    pub fn place_address(
        &mut self,
        expr: &Expr,
        dst: Reg,
        with_high: bool,
        span: Span,
    ) -> Result<Region, Diagnostic> {
        let place = self.locate_place(expr, dst)?;
        let high = match with_high {
            true => Some(next(dst, expr)?),
            false => None,
        };
        match place.base {
            Base::Direct(first) => {
                let slot = Slot(first.0 + place.offset as usize);
                self.code.push(Code::Address {
                    dst,
                    slot,
                    high: false,
                });
                if let Some(dst) = high {
                    self.code.push(Code::Address {
                        dst,
                        slot,
                        high: true,
                    });
                }
                Ok(self.regions.of_variable(first))
            }
            Base::Indirect(reg, region) => {
                if reg != dst {
                    return Err(unsupported("this address", span));
                }
                if place.offset != 0 {
                    self.emit(Instruction::Adi {
                        dst,
                        imm: place.offset as u8,
                    });
                }
                if let Some(dst) = high {
                    self.code.push(Code::Page { dst, region });
                }
                Ok(region)
            }
        }
    }
}
