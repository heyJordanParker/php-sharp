//! The length of a text in characters, read where the text lies. That of an ASCII text is the number of its bytes, and a
//! text says whether it is one: a short one by its bytes, and another by a mark it keeps once that was asked.

use inkwell::AddressSpace;
use inkwell::IntPredicate;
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
use crate::mir::Expression;
use crate::mir::Type;

/// The bit of each byte of a word that no ASCII byte has.
const HIGH: u64 = u64::MAX / 255 * 0x80;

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

/// Whether the call is one of a text in UTF-8.
pub(super) fn is_plain(arguments: &[Expression]) -> bool {
    matches!(arguments, [_, encoding]
        if matches!(without_site(encoding), Expression::Text(name) if name == b"UTF-8"))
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
        let [start, length] = self.held_text(object)?;
        let (start, length) = (start.into_pointer_value(), length.into_int_value());
        let table = self.table_of(object)?;
        let whole = inline_text(self.context, self.module).as_pointer_value();
        let is_beside = self.builder.build_int_compare(IntPredicate::EQ, table, whole, "")?;
        let most = integer.const_int(WHOLE_WORDS as u64, false);
        let is_short = self.builder.build_int_compare(IntPredicate::ULE, length, most, "")?;
        let (reads, keeps) = (self.block("reads"), self.block("keeps"));
        let (asks, after) = (self.block("asks"), self.block("after"));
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
        self.expect(is_ascii, after, asks)?;

        self.builder.position_at_end(keeps);
        let more = self.builder.build_int_add(length, integer.const_int(7, false), "")?;
        let whole = self.builder.build_and(more, integer.const_int(!7, false), "")?;
        // SAFETY: a text that lies beside its object keeps the word after its last whole one.
        let beside = unsafe { self.builder.build_gep(self.context.i8_type(), start, &[whole], "")? };
        let own = self.builder.build_struct_gep(layouts::string(self.context), object, 4, "")?;
        let kept = self.builder.build_select(is_beside, beside, own, "")?.into_pointer_value();
        let kept = self.builder.build_load(integer, kept, "")?.into_int_value();
        let is_ascii = self.is_marked(kept)?;
        self.expect(is_ascii, after, asks)?;

        self.builder.position_at_end(asks);
        let encoding = self.lend(encoding)?.0;
        let asked = self.length_asked(object, encoding.into_pointer_value())?;
        let from = self.current()?;
        self.builder.build_unconditional_branch(after)?;

        self.builder.position_at_end(after);
        let phi = self.builder.build_phi(integer, "")?;
        phi.add_incoming(&[(&length, reads), (&length, keeps), (&asked, from)]);
        self.let_go(text, lent)?;

        Ok(phi.as_basic_value())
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
