//! The length of a text in characters, read where the text lies. That of an ASCII text is the number of its bytes, and a
//! text says whether it is one: a short one by its bytes, and another by a mark it keeps once that was asked.

use inkwell::AddressSpace;
use inkwell::IntPredicate;
use inkwell::basic_block::BasicBlock;
use inkwell::context::Context;
use inkwell::module::Linkage;
use inkwell::module::Module;
use inkwell::values::BasicValueEnum;
use inkwell::values::GlobalValue;
use inkwell::values::IntValue;
use inkwell::values::PointerValue;

use super::Failure;
use super::WHOLE_WORDS;
use super::Writer;
use super::borrow::without_site;
use super::layouts;
use super::letters;
use crate::mir::Expression;
use crate::mir::Type;

/// The bit of each byte of a word that no ASCII byte has.
pub(super) const HIGH: u64 = u64::MAX / 255 * 0x80;

/// sharp/runtime's function that gives the number of characters of a text, and takes the name of its encoding.
pub(super) const LENGTH: &str = "sharp_mb_strlen";

/// The table of a text whose bytes lie in the memory of its object.
pub(super) fn inline_text<'context>(context: &'context Context, module: &Module<'context>) -> GlobalValue<'context> {
    module.get_global("sharp_inline_text").unwrap_or_else(|| {
        let table = module.add_global(layouts::table(context), None, "sharp_inline_text");
        table.set_constant(true);

        table
    })
}

/// The most bytes a text is compared with where it lies.
const MOST_BYTES: usize = 16;

/// The bytes the source writes, where they are few and some.
pub(super) fn few_bytes(expression: &Expression) -> Option<&[u8]> {
    match without_site(expression) {
        Expression::Text(bytes) if (1..=MOST_BYTES).contains(&bytes.len()) => Some(bytes),
        _ => None,
    }
}

/// Whether the call is one of a text in UTF-8.
pub(super) fn is_plain(arguments: &[Expression]) -> bool {
    matches!(arguments, [_, encoding]
        if matches!(without_site(encoding), Expression::Text(name) if name == b"UTF-8"))
}

/// The blocks that code goes on in where a text says that it is ASCII, and where it does not.
struct Plain<'context> {
    then: BasicBlock<'context>,
    otherwise: BasicBlock<'context>,
}

impl<'context, 'body> Writer<'context, '_, 'body> {
    /// The number of characters of the text, which `call` asks sharp/runtime for where the text does not say it.
    pub(super) fn length_of(
        &mut self,
        text: &'body Expression,
        encoding: &'body Expression,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let integer = self.context.i64_type();
        let (text, lent) = self.lend(text)?;
        let object = text.into_pointer_value();
        let after = self.block("after");
        let (_, length, plain) = self.ascii_text(object)?;
        self.builder.build_unconditional_branch(after)?;

        self.builder.position_at_end(plain.otherwise);
        let encoding = self.lend(encoding)?.0;
        let asked = self.length_asked(object, encoding.into_pointer_value())?;
        let from = self.current()?;
        self.builder.build_unconditional_branch(after)?;

        self.builder.position_at_end(after);
        let phi = self.builder.build_phi(integer, "")?;
        phi.add_incoming(&[(&length, plain.then), (&asked, from)]);
        self.let_go(text, lent)?;

        Ok(phi.as_basic_value())
    }

    /// The number of the character at the place of the text, or below 0 where it has none there.
    pub(super) fn letter_at(
        &mut self,
        text: &'body Expression,
        at: &'body Expression,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let integer = self.context.i64_type();
        let (text, lent) = self.lend_beside(text, &[at], false)?;
        let at = self.value(at)?.into_int_value();
        let object = text.into_pointer_value();
        let (reads, after) = (self.block("reads"), self.block("after"));
        let (start, length, plain) = self.ascii_text(object)?;
        let is_there = self.builder.build_int_compare(IntPredicate::ULT, at, length, "")?;
        self.expect(is_there, reads, after)?;

        self.builder.position_at_end(reads);
        // SAFETY: the text has a byte at the place.
        let place = unsafe { self.builder.build_in_bounds_gep(self.context.i8_type(), start, &[at], "")? };
        let byte = self.builder.build_load(self.context.i8_type(), place, "")?.into_int_value();
        let byte = self.builder.build_int_z_extend(byte, integer, "")?;
        let read = self.builder.build_or(byte, integer.const_int(letters::ONE.cast_unsigned(), false), "")?;
        self.builder.build_unconditional_branch(after)?;

        self.builder.position_at_end(plain.otherwise);
        let function = self.letter_function(letters::AT, &[text, at.into()], Some(Type::Int));
        let asked = self.called(function, &[text.into(), at.into()])?;
        let from = self.current()?;
        self.builder.build_unconditional_branch(after)?;

        self.builder.position_at_end(after);
        let phi = self.builder.build_phi(integer, "")?;
        phi.add_incoming(&[(&integer.const_all_ones(), plain.then), (&read, reads), (&asked, from)]);
        self.let_go(text, lent)?;

        Ok(phi.as_basic_value())
    }

    /// Where the text starts and how many bytes it has, and the blocks that go on where the text says that each of them
    /// is ASCII, which the next code goes to, and where it does not.
    fn ascii_text(
        &mut self,
        object: PointerValue<'context>,
    ) -> Result<(PointerValue<'context>, IntValue<'context>, Plain<'context>), Failure> {
        let integer = self.context.i64_type();
        let [start, length] = self.held_text(object)?;
        let (start, length) = (start.into_pointer_value(), length.into_int_value());
        let table = self.table_of(object)?;
        let whole = inline_text(self.context, self.module).as_pointer_value();
        let is_beside = self.builder.build_int_compare(IntPredicate::EQ, table, whole, "")?;
        let most = integer.const_int(WHOLE_WORDS as u64, false);
        let is_short = self.builder.build_int_compare(IntPredicate::ULE, length, most, "")?;
        let (reads, keeps) = (self.block("reads"), self.block("keeps"));
        let plain = Plain { then: self.block("plain"), otherwise: self.block("asks") };
        let is_whole = self.builder.build_and(is_beside, is_short, "")?;
        self.builder.build_conditional_branch(is_whole, reads, keeps)?;

        self.builder.position_at_end(reads);
        // A text of no bytes has none to read, and one of a word has no second one.
        let word = integer.const_int(8, false);
        let is_none = self.builder.build_int_compare(IntPredicate::EQ, length, integer.const_zero(), "")?;
        let first = self.builder.build_select(is_none, self.no_bytes(), start, "")?.into_pointer_value();
        // SAFETY: the address is read only where the text goes on past its first word.
        let next = unsafe { self.builder.build_gep(self.context.i8_type(), start, &[word], "")? };
        let goes_on = self.builder.build_int_compare(IntPredicate::UGT, length, word, "")?;
        let next = self.builder.build_select(goes_on, next, first, "")?.into_pointer_value();
        let first = self.builder.build_load(integer, first, "")?.into_int_value();
        let next = self.builder.build_load(integer, next, "")?.into_int_value();
        let both = self.builder.build_or(first, next, "")?;
        let high = self.builder.build_and(both, integer.const_int(HIGH, false), "")?;
        let is_ascii = self.builder.build_int_compare(IntPredicate::EQ, high, integer.const_zero(), "")?;
        self.expect(is_ascii, plain.then, plain.otherwise)?;

        self.builder.position_at_end(keeps);
        let more = self.builder.build_int_add(length, integer.const_int(7, false), "")?;
        let whole = self.builder.build_and(more, integer.const_int(!7, false), "")?;
        // SAFETY: a text that lies beside its object keeps the word after its last whole one.
        let beside = unsafe { self.builder.build_gep(self.context.i8_type(), start, &[whole], "")? };
        let own = self.builder.build_struct_gep(layouts::string(self.context), object, 4, "")?;
        let kept = self.builder.build_select(is_beside, beside, own, "")?.into_pointer_value();
        let kept = self.builder.build_load(integer, kept, "")?.into_int_value();
        let is_ascii = self.is_marked(kept)?;
        self.expect(is_ascii, plain.then, plain.otherwise)?;
        self.builder.position_at_end(plain.then);

        Ok((start, length, plain))
    }

    fn length_asked(
        &self,
        text: PointerValue<'context>,
        encoding: PointerValue<'context>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let given = [text.into(), encoding.into()];
        let function = self.letter_function(LENGTH, &given, Some(Type::Int));

        self.called(function, &given.map(Into::into))
    }

    /// Whether what a text keeps says that each of its bytes is ASCII.
    pub(super) fn is_marked(&self, kept: IntValue<'context>) -> Result<IntValue<'context>, Failure> {
        let ascii = self.context.i64_type().const_int(layouts::ASCII, false);
        let marks = self.builder.build_and(kept, ascii, "")?;

        Ok(self.builder.build_int_compare(IntPredicate::EQ, marks, ascii, "")?)
    }

    /// Whether the text starts, or ends, with the bytes, which the source writes. No call asks it.
    pub(super) fn holds_bytes(
        &mut self,
        text: &'body Expression,
        bytes: &[u8],
        is_start: bool,
    ) -> Result<IntValue<'context>, Failure> {
        let (integer, byte) = (self.context.i64_type(), self.context.i8_type());
        let pointer = self.context.ptr_type(AddressSpace::default());
        let truth = self.context.bool_type();
        let (text, lent) = self.lend_beside(text, &[], false)?;
        let object = text.into_pointer_value();
        let (compares, after) = (self.block("compares"), self.block("after"));
        let [start, length] = self.held_text(object)?;
        let (start, length) = (start.into_pointer_value(), length.into_int_value());
        let count = integer.const_int(bytes.len() as u64, false);
        let enough = self.builder.build_int_compare(IntPredicate::UGE, length, count, "")?;
        let before = self.current()?;
        self.builder.build_conditional_branch(enough, compares, after)?;
        self.builder.position_at_end(compares);
        let from = if is_start {
            start
        } else {
            let at = self.builder.build_int_sub(length, count, "")?;
            // SAFETY: the text is at least that long.
            unsafe { self.builder.build_in_bounds_gep(byte, start, &[at], "")? }
        };
        let written = self.context.const_string(bytes, false);
        let held = self.module.add_global(written.get_type(), None, "bytes");
        held.set_initializer(&written);
        held.set_constant(true);
        held.set_unnamed_addr(true);
        held.set_linkage(inkwell::module::Linkage::Private);
        // LLVM writes the comparison of a few bytes, whose number it knows, as that of one word or two.
        let compare = self.module.get_function("bcmp").unwrap_or_else(|| {
            let signature = self.context.i32_type().fn_type(&[pointer.into(), pointer.into(), integer.into()], false);

            self.module.add_function("bcmp", signature, None)
        });
        let order = self.called(compare, &[from.into(), held.as_pointer_value().into(), count.into()])?;
        let order = order.into_int_value();
        let same = self.builder.build_int_compare(IntPredicate::EQ, order, order.get_type().const_zero(), "")?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        let phi = self.builder.build_phi(truth, "")?;
        phi.add_incoming(&[(&truth.const_zero(), before), (&same, compares)]);
        self.let_go(text, lent)?;

        Ok(phi.as_basic_value().into_int_value())
    }

    /// Eight bytes of 0.
    fn no_bytes(&self) -> PointerValue<'context> {
        let integer = self.context.i64_type();
        let global = self.module.get_global("no_bytes").unwrap_or_else(|| {
            let global = self.module.add_global(integer, Some(AddressSpace::default()), "no_bytes");
            global.set_initializer(&integer.const_zero());
            global.set_constant(true);
            global.set_linkage(Linkage::Private);

            global
        });

        global.as_pointer_value()
    }
}
