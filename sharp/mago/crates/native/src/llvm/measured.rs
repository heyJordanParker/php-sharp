//! Where the bytes of a text start and how many there are, in locals of their own for a text that a loop cuts.
//!
//! A loop over the characters of a text asks for both at every turn. What the body calls may write any memory, so LLVM
//! would read them from the text again each time. Nothing changes a text that a local holds, so a local that is given
//! one text has them for as long.

use inkwell::AddressSpace;
use inkwell::IntPredicate;
use inkwell::types::BasicType;
use inkwell::values::BasicValueEnum;
use inkwell::values::IntValue;
use inkwell::values::PointerValue;
use mago_hash::HashMap;

use super::Failure;
use super::Writer;
use super::borrow::changed_by;
use super::memory::Memory;
use crate::characters;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Statement;
use crate::walk::Node;
use crate::walk::each_in;

/// The slots of where the bytes of each such local's text start, and of how many there are.
pub(super) type Measured<'context> = HashMap<usize, [PointerValue<'context>; 2]>;

const CUTS: [&str; 4] = ["sharp_text_character_end", "sharp_text_part", "sharp_text_after", characters::WALKED];

/// The locals that a loop cuts and that only one statement writes.
fn cut(function: &Function) -> Vec<usize> {
    let mut cut = Vec::new();
    let mut writes = vec![0usize; function.locals.len()];
    let mut sets = writes.clone();
    each_in(&function.body, &mut |node| {
        changed_by(node, &mut |local| writes[local.0] += 1);
        match node {
            Node::Statement(Statement::Set(local, _)) => sets[local.0] += 1,
            Node::Expression(Expression::Runtime(symbol, _, taken)) if CUTS.contains(symbol) => {
                if let Some(Expression::Local(text)) = taken.first()
                    && !cut.contains(&text.0)
                {
                    cut.push(text.0);
                }
            }
            _ => {}
        }
    });
    cut.retain(|local| *local >= function.parameters && writes[*local] == 1 && sets[*local] == 1);

    cut
}

impl<'context, 'body> Writer<'context, '_, 'body> {
    /// Makes room for the start and the length of each text of the function that a loop cuts.
    pub(super) fn measure(&mut self, function: &Function) -> Result<(), Failure> {
        let integer = self.context.i64_type();
        for local in cut(function) {
            let slots = [self.builder.build_alloca(integer, "start")?, self.builder.build_alloca(integer, "length")?];
            self.measured.insert(local, slots);
        }

        Ok(())
    }

    /// Reads the start and the length of the text that the local was just given.
    pub(super) fn measured_as(&self, local: Local) -> Result<(), Failure> {
        let Some(slots) = self.measured.get(&local.0) else {
            return Ok(());
        };
        let text = self.load(local.0)?.into_pointer_value();
        for (slot, word) in slots.iter().zip(self.text_words(text)?) {
            self.builder.build_store(*slot, word)?;
        }

        Ok(())
    }

    /// The start and the length of the text the local holds, where they stand in locals.
    pub(super) fn measured(&self, text: &Expression) -> Result<Option<[IntValue<'context>; 2]>, Failure> {
        let Expression::Local(local) = text else {
            return Ok(None);
        };
        let Some(slots) = self.measured.get(&local.0).filter(|_| self.is_at_hand(text)) else {
            return Ok(None);
        };
        let read =
            |slot| Ok::<_, Failure>(self.builder.build_load(self.context.i64_type(), slot, "")?.into_int_value());

        Ok(Some([read(slots[0])?, read(slots[1])?]))
    }

    /// What the runtime's function `symbol` gives of a text whose start and length stand in locals.
    pub(super) fn cut_measured(
        &mut self,
        symbol: &str,
        taken: &'body [Expression],
    ) -> Result<Option<BasicValueEnum<'context>>, Failure> {
        let [text, first, rest @ ..] = taken else {
            return Ok(None);
        };
        if !CUTS.contains(&symbol) {
            return Ok(None);
        }
        let Some([start, length]) = self.measured(text)? else {
            return Ok(None);
        };
        let integer = self.context.i64_type();
        let one = integer.const_int(1, false);
        let first = self.value(first)?.into_int_value();
        let [second] = rest else {
            let byte = self.byte_at(start, first)?;
            let known = |size: u64| byte.get_type().const_int(size, false);
            let more = |least: u64| {
                let more = self.builder.build_int_compare(IntPredicate::UGE, byte, known(least), "")?;

                Ok::<_, Failure>(self.builder.build_int_z_extend(more, integer, "")?)
            };
            let (wide, after) = (self.block("wide"), self.block("after"));
            let next = self.builder.build_int_nuw_add(first, one, "")?;
            let is_wide = self.builder.build_int_compare(IntPredicate::UGE, byte, known(0xc0), "")?;
            let before = self.current()?;
            self.builder.build_conditional_branch(is_wide, wide, after)?;
            self.builder.position_at_end(wide);
            let mut end = self.builder.build_int_nuw_add(next, one, "")?;
            for least in [0xe0, 0xf0] {
                end = self.builder.build_int_nuw_add(end, more(least)?, "")?;
            }
            self.builder.build_unconditional_branch(after)?;
            self.builder.position_at_end(after);
            let held = self.builder.build_phi(integer, "")?;
            held.add_incoming(&[(&next, before), (&end, wide)]);

            return Ok(Some(held.as_basic_value()));
        };
        let second = self.value(second)?.into_int_value();
        if symbol == "sharp_text_after" {
            let is_last = self.builder.build_int_compare(IntPredicate::SGE, first, length, "")?;
            let next = self.builder.build_int_nuw_add(first, second, "")?;

            return Ok(Some(self.builder.build_select(is_last, integer.const_all_ones(), next, "")?));
        }
        let (letter, part, after) = (self.block("letter"), self.block("part"), self.block("after"));
        let size = self.builder.build_int_nuw_sub(second, first, "")?;
        let is_letter = self.builder.build_int_compare(IntPredicate::EQ, size, one, "")?;
        self.builder.build_conditional_branch(is_letter, letter, part)?;
        self.builder.position_at_end(letter);
        let byte = self.byte_at(start, first)?;
        let is_number = symbol == characters::WALKED;
        let single: BasicValueEnum<'context> = if is_number {
            self.builder.build_int_z_extend(byte, integer, "")?.into()
        } else {
            self.letter(byte)?.into()
        };
        self.builder.build_unconditional_branch(after)?;
        let single_end = self.current()?;
        self.builder.position_at_end(part);
        let pointer = self.context.ptr_type(AddressSpace::default());
        let signature = single.get_type().fn_type(&[pointer.into(), integer.into(), integer.into()], false);
        let cuts = self.runtime_function(symbol, signature);
        let (text, _) = self.glance(text)?;
        let several = self.called(cuts, &[text.into(), first.into(), second.into()])?;
        self.builder.build_unconditional_branch(after)?;
        let several_end = self.current()?;
        self.builder.position_at_end(after);
        let held = self.builder.build_phi(single.get_type(), "")?;
        held.add_incoming(&[(&single, single_end), (&several, several_end)]);

        Ok(Some(held.as_basic_value()))
    }

    fn byte_at(&self, start: IntValue<'context>, at: IntValue<'context>) -> Result<IntValue<'context>, Failure> {
        let (byte, pointer) = (self.context.i8_type(), self.context.ptr_type(AddressSpace::default()));
        let start = self.builder.build_int_to_ptr(start, pointer, "")?;
        // SAFETY: the character starts inside the text.
        let place = unsafe { self.builder.build_in_bounds_gep(byte, start, &[at], "")? };

        Memory::Byte.read(self.context, self.builder.build_load(byte, place, "")?.into_int_value())
    }

    /// The text of the byte, with a holder. LLVM is told what it holds, so what the code asks of it reads no memory.
    fn letter(&self, byte: IntValue<'context>) -> Result<PointerValue<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let signature = pointer.fn_type(&[byte.get_type().into()], false);
        let letter = self.called(self.runtime_function("sharp_text_letter_of", signature), &[byte.into()])?;
        let letter = letter.into_pointer_value();
        let (start, length) = self.text_parts(letter)?;
        let held =
            Memory::Byte.read(self.context, self.builder.build_load(byte.get_type(), start, "")?.into_int_value())?;
        let one = length.get_type().const_int(1, false);
        for (value, known) in [(length, one), (held, byte)] {
            let is_known = self.builder.build_int_compare(IntPredicate::EQ, value, known, "")?;
            let signature = self.context.void_type().fn_type(&[is_known.get_type().into()], false);
            self.builder.build_call(self.runtime_function("llvm.assume", signature), &[is_known.into()], "")?;
        }

        Ok(letter)
    }
}
