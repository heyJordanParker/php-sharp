//! How a program puts a `string` together, which the runtime does in one step from the parts.

use inkwell::AddressSpace;
use inkwell::IntPredicate;
use inkwell::builder::Builder;
use inkwell::module::Linkage;
use inkwell::types::BasicMetadataTypeEnum;
use inkwell::types::FunctionType;
use inkwell::values::BasicMetadataValueEnum;
use inkwell::values::BasicValueEnum;
use inkwell::values::CallSiteValue;
use inkwell::values::FunctionValue;
use inkwell::values::IntValue;
use inkwell::values::PointerValue;

use super::Failure;
use super::Writer;
use super::layouts;
use super::memory::Memory;
use crate::characters;
use crate::mir::Expression;
use crate::mir::Local;
use crate::mir::Statement;
use crate::views;
use crate::walk::Node;
use crate::walk::each;

/// What a part has in place of a length where it is an `int`, as sharp/runtime reads it.
const INT: u64 = u64::MAX;

/// The most digits that a number is written with zeros up to as a part, whose width [`INT`] is less by.
const WIDE: i64 = 18;

/// The most parts that a text grows by one after the other.
const PIECES: usize = 2;

/// The most parts that a function of their own joins.
const JOINED: usize = 12;

/// The most bytes that a text has in its own object where the runtime joins it, as sharp/runtime does.
const WHOLE_MOST: u64 = 1000;

/// The most bytes of a joined text whose words are put together in registers, which two of them hold.
const WORDS: u64 = 16;

/// The bits of the word of a `string` that a part takes beside its length.
const KNOWN: u64 = layouts::TEXT_UTF8 | layouts::TEXT_ASCII;

/// Parts worked out for the runtime: two words of each, and the objects to let go of after it read them.
struct Parts<'context> {
    words: Vec<BasicValueEnum<'context>>,
    /// Each of them, where they are few and none is an `int`. A text then grows by one after the other.
    pieces: Vec<Piece<'context>>,
    owned: Vec<BasicValueEnum<'context>>,
}

impl Parts<'_> {
    /// The parts, which are added at once where one of them may be bytes of the text that they are added to, as `is_first`
    /// says of a read of it. Its bytes move as it grows.
    fn apart(mut self, leaves: &[&Expression], is_first: &dyn Fn(&Expression) -> bool) -> Self {
        let mut reads = false;
        for leaf in leaves {
            each(leaf, &mut |node| reads |= matches!(node, Node::Expression(read) if is_first(read)));
        }
        if reads && self.pieces.len() > 1 {
            self.pieces.clear();
        }

        self
    }
}

/// What a text grows by at once.
enum Piece<'context> {
    /// Where the bytes start, and how many there are with what is known of them.
    Bytes([BasicValueEnum<'context>; 2]),
    Letter(IntValue<'context>),
}

/// A part as it is worked out.
enum Value<'context> {
    Text(PointerValue<'context>),
    /// Where the bytes start, and how many there are with what is known of them.
    Bytes([BasicValueEnum<'context>; 2]),
    /// A character, which the number holds the bytes of.
    Letter(IntValue<'context>),
    Int(BasicValueEnum<'context>),
    /// An `int` with zeros before it, up to as many digits.
    Padded(BasicValueEnum<'context>, u64),
}

/// The parts that a text in a slot grows by.
pub(super) struct Grown<'context>(Parts<'context>);

impl<'context, 'body> Writer<'context, '_, 'body> {
    /// How many characters the `string` has: as many as bytes, where it is known that each is one.
    pub(super) fn characters(&mut self, text: &'body Expression) -> Result<IntValue<'context>, Failure> {
        let integer = self.context.i64_type();
        let (text, lent) = self.glance(text)?;
        let word = self.builder.build_struct_gep(layouts::string(self.context), text.into_pointer_value(), 2, "")?;
        let word = Memory::Word.read(self.context, self.builder.build_load(integer, word, "")?.into_int_value())?;
        let bytes = self.text_length(word)?;
        let known = self.builder.build_and(word, integer.const_int(layouts::TEXT_ASCII, false), "")?;
        let unknown = self.builder.build_int_compare(IntPredicate::EQ, known, integer.const_zero(), "")?;
        let (counts, after, before) = (self.block("counts"), self.block("after"), self.current()?);
        self.builder.build_conditional_branch(unknown, counts, after)?;
        self.builder.position_at_end(counts);
        let count = self.module.get_function("sharp_text_characters").unwrap_or_else(|| {
            let signature = integer.fn_type(&[self.context.ptr_type(AddressSpace::default()).into()], false);
            self.module.add_function("sharp_text_characters", signature, None)
        });
        let counted = self.called(count, &[text.into()])?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        let characters = self.builder.build_phi(integer, "")?;
        characters.add_incoming(&[(&bytes, before), (&counted, counts)]);
        self.let_go(text, lent)?;

        Ok(characters.as_basic_value().into_int_value())
    }

    pub(super) fn join(&mut self, parts: &'body [Expression]) -> Result<BasicValueEnum<'context>, Failure> {
        let mut leaves = Vec::new();
        for part in parts {
            flatten(part, &mut leaves);
        }
        if let [first @ Expression::Local(local), more @ ..] = leaves.as_slice()
            && !more.is_empty()
            && self.ends.moves.contains(&std::ptr::from_ref(*first))
        {
            return self.join_onto(*local, more);
        }
        let (values, owned) = self.values_of(&leaves)?;
        let words = self.words_of(&values)?;
        let joined = if values.len() <= JOINED {
            let joiner = self.joiner(&words)?;
            self.called(joiner, &given(&words).collect::<Vec<_>>())?
        } else {
            let (array, count) = self.listed(&words)?;
            self.called(self.runtime.join, &[array.into(), count])?
        };
        for value in owned {
            self.release(value)?;
        }

        Ok(joined)
    }

    /// The function that joins parts of these kinds. It takes each word of them that is no constant.
    fn joiner(&self, words: &[BasicValueEnum<'context>]) -> Result<FunctionValue<'context>, Failure> {
        let (pointer, integer) = (self.context.ptr_type(AddressSpace::default()), self.context.i64_type());
        let (joiner, parts) = match self.of_kinds("join", &[], words)? {
            (joiner, Some(parts)) => (joiner, parts),
            (joiner, None) => return Ok(joiner),
        };
        let builder = self.context.create_builder();
        let [start, short, long] = ["start", "short", "long"].map(|name| self.context.append_basic_block(joiner, name));
        builder.position_at_end(start);
        let (lengths, [length, known]) = self.lengths_of(&builder, &parts)?;
        let most = integer.const_int(WHOLE_MOST, false);
        let is_long = builder.build_int_compare(IntPredicate::UGT, length, most, "")?;
        let (few, more) =
            (self.context.append_basic_block(joiner, "few"), self.context.append_basic_block(joiner, "more"));
        let after_one = builder.build_int_sub(length, integer.const_int(1, false), "")?;
        let is_few = builder.build_int_compare(IntPredicate::ULT, after_one, integer.const_int(WORDS, false), "")?;
        builder.build_conditional_branch(is_few, few, more)?;

        builder.position_at_end(few);
        builder.build_return(Some(&self.of_few(&builder, &parts, &lengths, [length, known])?))?;

        builder.position_at_end(more);
        builder.build_conditional_branch(is_long, long, short)?;

        builder.position_at_end(short);
        let text =
            self.runtime_function("sharp_text_unwritten", pointer.fn_type(&[integer.into(), integer.into()], false));
        let text = given_by(builder.build_call(text, &[length.into(), known.into()], "")?)?.into_pointer_value();
        let to = builder.build_struct_gep(layouts::string(self.context), text, 3, "")?;
        self.write_each(&builder, &parts, &lengths, to)?;
        builder.build_return(Some(&text))?;

        builder.position_at_end(long);
        let (array, count) = self.stored(&builder, &parts)?;
        let text = given_by(builder.build_call(self.runtime.join, &[array.into(), count.into()], "")?)?;
        builder.build_return(Some(&text))?;

        Ok(joiner)
    }

    /// The function that adds parts of these kinds to a text, whose holder it takes, before each word of them that is no
    /// constant. A text with room for them grows where it is.
    fn adder(&self, words: &[BasicValueEnum<'context>]) -> Result<FunctionValue<'context>, Failure> {
        let (pointer, integer) = (self.context.ptr_type(AddressSpace::default()), self.context.i64_type());
        let (adder, parts) = match self.of_kinds("add", &[pointer.into()], words)? {
            (adder, Some(parts)) => (adder, parts),
            (adder, None) => return Ok(adder),
        };
        let text = adder.get_first_param().ok_or(Failure::new("an addition has no text"))?;
        let builder = self.context.create_builder();
        let [start, here, moved] = ["start", "here", "moved"].map(|name| self.context.append_basic_block(adder, name));
        builder.position_at_end(start);
        let (lengths, [length, known]) = self.lengths_of(&builder, &parts)?;
        let room = self.runtime_function("sharp_text_room", pointer.fn_type(&[pointer.into(), integer.into()], false));
        let room = given_by(builder.build_call(room, &[text.into(), length.into()], "")?)?.into_pointer_value();
        let has_room = builder.build_is_not_null(room, "")?;
        builder.build_conditional_branch(has_room, here, moved)?;

        builder.position_at_end(here);
        self.write_each(&builder, &parts, &lengths, room)?;
        let signature = self.context.void_type().fn_type(&[pointer.into(), integer.into(), integer.into()], false);
        let filled = self.runtime_function("sharp_text_filled", signature);
        builder.build_call(filled, &[text.into(), length.into(), known.into()], "")?;
        builder.build_return(Some(&text))?;

        builder.position_at_end(moved);
        let (array, count) = self.stored(&builder, &parts)?;
        let longer = builder.build_call(self.runtime.append, &[text.into(), array.into(), count.into()], "")?;
        builder.build_return(Some(&given_by(longer)?))?;

        Ok(adder)
    }

    /// The function of the name for parts of these kinds, which takes `first` and then each word of the parts that is no
    /// constant, and the parts as its code reads them, where it has no code yet.
    #[expect(clippy::type_complexity, reason = "it is the parts as every function here takes them")]
    fn of_kinds(
        &self,
        name: &str,
        first: &[BasicMetadataTypeEnum<'context>],
        words: &[BasicValueEnum<'context>],
    ) -> Result<(FunctionValue<'context>, Option<Vec<[IntValue<'context>; 2]>>), Failure> {
        let (pointer, integer) = (self.context.ptr_type(AddressSpace::default()), self.context.i64_type());
        let kinds: Vec<Option<u64>> = words.iter().map(|word| kind_of(*word)).collect();
        let name = kinds.iter().fold(name.to_owned(), |name, kind| match kind {
            Some(kind) => format!("{name}.{kind:x}"),
            None => format!("{name}.w"),
        });
        if let Some(found) = self.module.get_function(&name) {
            return Ok((found, None));
        }
        let unknown = kinds.iter().filter(|kind| kind.is_none()).map(|_| integer.into());
        let taken: Vec<_> = first.iter().copied().chain(unknown).collect();
        let function = self.module.add_function(&name, pointer.fn_type(&taken, false), Some(Linkage::Internal));
        let mut arguments = function.get_param_iter().skip(first.len());
        let mut parts = Vec::with_capacity(kinds.len());
        for kind in kinds {
            parts.push(match kind {
                Some(kind) => integer.const_int(kind, false),
                None => arguments.next().ok_or(Failure::new("a text has too few parts"))?.into_int_value(),
            });
        }

        Ok((function, Some(parts.as_chunks::<2>().0.to_vec())))
    }

    /// The length of each part, and that of all of them together with what is known of all their bytes.
    fn lengths_of(
        &self,
        builder: &Builder<'context>,
        parts: &[[IntValue<'context>; 2]],
    ) -> Result<(Vec<IntValue<'context>>, [IntValue<'context>; 2]), Failure> {
        let integer = self.context.i64_type();
        let length_of = self
            .runtime_function("sharp_text_length_of_part", integer.fn_type(&[integer.into(), integer.into()], false));
        let (mut length, mut known) = (integer.const_zero(), integer.const_int(KNOWN, false));
        let mut lengths = Vec::with_capacity(parts.len());
        for [word, kind] in parts {
            let own = given_by(builder.build_call(length_of, &[(*word).into(), (*kind).into()], "")?)?.into_int_value();
            length = builder.build_int_add(length, own, "")?;
            known = builder.build_and(known, *kind, "")?;
            lengths.push(own);
        }

        Ok((lengths, [length, known]))
    }

    /// Writes the parts one after the other from `to` on.
    fn write_each(
        &self,
        builder: &Builder<'context>,
        parts: &[[IntValue<'context>; 2]],
        lengths: &[IntValue<'context>],
        to: PointerValue<'context>,
    ) -> Result<(), Failure> {
        let (pointer, integer) = (self.context.ptr_type(AddressSpace::default()), self.context.i64_type());
        let write = self.runtime_function(
            "sharp_text_write_part",
            self.context.void_type().fn_type(&[integer.into(), integer.into(), integer.into(), pointer.into()], false),
        );
        let mut to = to;
        for ([word, kind], length) in parts.iter().zip(lengths) {
            builder.build_call(write, &[(*word).into(), (*kind).into(), (*length).into(), to.into()], "")?;
            // SAFETY: the parts take the bytes of the text together.
            to = unsafe { builder.build_gep(self.context.i8_type(), to, &[*length], "")? };
        }

        Ok(())
    }

    /// The parts in an array of the function that the builder writes, and how many there are.
    fn stored(
        &self,
        builder: &Builder<'context>,
        parts: &[[IntValue<'context>; 2]],
    ) -> Result<(PointerValue<'context>, IntValue<'context>), Failure> {
        let integer = self.context.i64_type();
        let count = integer.const_int(parts.len() as u64, false);
        let array = builder.build_array_alloca(integer.array_type(2), count, "parts")?;
        for (at, part) in parts.iter().enumerate() {
            for (word, value) in part.iter().enumerate() {
                let places = [at, word].map(|place| integer.const_int(place as u64, false));
                // SAFETY: the array has a place for each word of each part.
                let place = unsafe { builder.build_gep(integer.array_type(2), array, &places, "")? };
                builder.build_store(place, *value)?;
            }
        }

        Ok((array, count))
    }

    /// The text of the parts, which are [`WORDS`] bytes at most together and whose lengths these are. Its words are put
    /// together in registers, since a processor waits to read a word it just wrote in parts, as the hash of a text reads
    /// it.
    fn of_few(
        &self,
        builder: &Builder<'context>,
        parts: &[[IntValue<'context>; 2]],
        lengths: &[IntValue<'context>],
        [length, known]: [IntValue<'context>; 2],
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let (pointer, integer) = (self.context.ptr_type(AddressSpace::default()), self.context.i64_type());
        let wide = self.context.i128_type();
        let bytes_of = self.runtime_function("sharp_text_bytes_of_part", wide.fn_type(&[integer.into(); 3], false));
        let (mut bytes, mut before) = (wide.const_zero(), integer.const_zero());
        for ([word, kind], length) in parts.iter().zip(lengths) {
            let own =
                given_by(builder.build_call(bytes_of, &[(*word).into(), (*kind).into(), (*length).into()], "")?)?;
            // Only a part of no bytes comes after all of them, and it goes anywhere.
            let bits = builder.build_left_shift(before, integer.const_int(3, false), "")?;
            let bits = builder.build_and(bits, integer.const_int(8 * WORDS - 1, false), "")?;
            let bits = builder.build_int_z_extend(bits, wide, "")?;
            let own = builder.build_left_shift(own.into_int_value(), bits, "")?;
            bytes = builder.build_or(bytes, own, "")?;
            before = builder.build_int_add(before, *length, "")?;
        }
        let low = builder.build_int_truncate(bytes, integer, "")?;
        let high = builder.build_right_shift(bytes, wide.const_int(64, false), false, "")?;
        let high = builder.build_int_truncate(high, integer, "")?;
        let of_bytes = self.runtime_function("sharp_text_of_two_words", pointer.fn_type(&[integer.into(); 4], false));

        given_by(builder.build_call(of_bytes, &[low.into(), high.into(), length.into(), known.into()], "")?)
    }

    /// The text of the local, which nothing reads after this, with the parts after it. It grows where it is, where it
    /// has room.
    fn join_onto(&mut self, local: Local, more: &[&'body Expression]) -> Result<BasicValueEnum<'context>, Failure> {
        let parts = self.parts(more)?;
        let text = self.load(local.0)?;
        self.builder.build_store(self.locals[local.0], self.kinds[local.0].const_zero())?;
        let (pointer, count) = (self.context.ptr_type(AddressSpace::default()), self.context.i64_type());
        let signature = pointer.fn_type(&[pointer.into(), pointer.into(), count.into()], false);
        let onto = self.runtime_function("sharp_text_join_onto", signature);
        let (array, count) = self.listed(&parts.words)?;
        let joined = self.called(onto, &[text.into(), array.into(), count])?;
        self.grew(Grown(parts))?;

        Ok(joined)
    }

    /// Writes `text = text + …` as an addition to the text the local holds, which grows in place where it is the only
    /// one that holds it. It says whether the value is one.
    pub(super) fn append_text(&mut self, local: Local, value: &'body Expression) -> Result<bool, Failure> {
        let mut leaves = Vec::new();
        flatten(value, &mut leaves);
        let [Expression::Local(first), more @ ..] = leaves.as_slice() else {
            return Ok(false);
        };
        if *first != local || more.is_empty() || more.iter().any(|part| writes(part, local)) {
            return Ok(false);
        }
        let parts = self.parts(more)?.apart(more, &|read| *read == Expression::Local(local));
        let slot = self.locals[local.0];
        let text = self.load(local.0)?;
        let grown = Grown(parts);
        let longer = self.grow_from(text, &grown)?;
        self.builder.build_store(slot, longer)?;
        self.grew(grown)?;

        Ok(true)
    }

    /// What the parts add to the text that the slot holds, once they are worked out, where that text is `first` and the
    /// parts do nothing else: the text then grows where it is.
    pub(super) fn grown(
        &mut self,
        value: &'body Expression,
        is_first: &dyn Fn(&Expression) -> bool,
    ) -> Result<Option<Grown<'context>>, Failure> {
        let mut leaves = Vec::new();
        flatten(value, &mut leaves);
        let [first, more @ ..] = leaves.as_slice() else {
            return Ok(None);
        };
        let quiet = |part: &&Expression| match part {
            Expression::IntToText(number) => self.is_quiet(number),
            Expression::Text(_) => true,
            part => self.is_quiet(part),
        };
        if more.is_empty() || !is_first(bare(first)) || !more.iter().all(quiet) {
            return Ok(None);
        }

        Ok(Some(Grown(self.parts(more)?.apart(more, is_first))))
    }

    /// Adds to the text in the slot as [`Self::grown`] and [`Self::grow`] do, of parts that run code, which may write the
    /// slot. A holder of its own keeps the text meanwhile, and gives it up where the slot still holds that text, so it
    /// grows where it is.
    pub(super) fn grow_after(
        &mut self,
        slot: PointerValue<'context>,
        memory: Memory<'context>,
        value: &'body Expression,
        is_first: &dyn Fn(&Expression) -> bool,
    ) -> Result<Option<BasicValueEnum<'context>>, Failure> {
        let mut leaves = Vec::new();
        flatten(value, &mut leaves);
        let [first, more @ ..] = leaves.as_slice() else {
            return Ok(None);
        };
        if more.is_empty() || !is_first(bare(first)) {
            return Ok(None);
        }
        let pointer = self.context.ptr_type(AddressSpace::default());
        let load = |writer: &Self| memory.read(writer.context, writer.builder.build_load(pointer, slot, "")?);
        let text = load(self)?;
        self.retain(text)?;
        let mark = self.kept.len();
        self.keep(text);
        let grown = Grown(self.parts(more)?.apart(more, is_first));
        self.kept.truncate(mark);
        let now = load(self)?;
        let is_same = self.builder.build_int_compare(
            IntPredicate::EQ,
            now.into_pointer_value(),
            text.into_pointer_value(),
            "",
        )?;
        let (same, other, after) = (self.block("same"), self.block("other"), self.block("after"));
        self.builder.build_conditional_branch(is_same, same, other)?;
        self.builder.position_at_end(same);
        self.release(text)?;
        let longer = self.grow_from(text, &grown)?;
        memory.tag(self.context, self.builder.build_store(slot, longer)?)?;
        let from_same = self.current()?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(other);
        let joined = self.grow_from(text, &grown)?;
        memory.tag(self.context, self.builder.build_store(slot, joined)?)?;
        self.release(now)?;
        let from_other = self.current()?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        let held = self.builder.build_phi(pointer, "")?;
        held.add_incoming(&[(&longer, from_same), (&joined, from_other)]);
        self.grew(grown)?;

        Ok(Some(held.as_basic_value()))
    }

    /// Adds the parts to the text in the slot, and gives it.
    pub(super) fn grow(
        &self,
        slot: PointerValue<'context>,
        memory: Option<Memory<'context>>,
        grown: &Grown<'context>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let mut text = self.builder.build_load(pointer, slot, "")?;
        if let Some(memory) = memory {
            text = memory.read(self.context, text)?;
        }
        let longer = self.grow_from(text, grown)?;
        let stored = self.builder.build_store(slot, longer)?;
        if let Some(memory) = memory {
            memory.tag(self.context, stored)?;
        }

        Ok(longer)
    }

    /// The text, whose holder this takes, with the parts after it.
    pub(super) fn grow_from(
        &self,
        text: BasicValueEnum<'context>,
        Grown(parts): &Grown<'context>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        if parts.pieces.is_empty() {
            if parts.words.len() > 2 * JOINED {
                let (array, count) = self.listed(&parts.words)?;

                return self.called(self.runtime.append, &[text.into(), array.into(), count]);
            }
            let adder = self.adder(&parts.words)?;
            let arguments: Vec<_> = std::iter::once(text.into()).chain(given(&parts.words)).collect();

            return self.called(adder, &arguments);
        }
        let pointer = self.context.ptr_type(AddressSpace::default());
        let signature = pointer.fn_type(&[pointer.into(), pointer.into(), self.context.i64_type().into()], false);
        let append = self.runtime_function("sharp_text_append_one", signature);
        let mut longer = text;
        for piece in &parts.pieces {
            longer = match piece {
                Piece::Bytes([start, word]) => {
                    let start = self.builder.build_int_to_ptr(start.into_int_value(), pointer, "")?;
                    self.append_piece(longer, start, word.into_int_value(), append)?
                }
                Piece::Letter(letter) => self.append_letter(longer, *letter, append)?,
            };
        }

        Ok(longer)
    }

    /// The text with the character after it, which most have one byte of.
    fn append_letter(
        &self,
        text: BasicValueEnum<'context>,
        letter: IntValue<'context>,
        append: FunctionValue<'context>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        /// The first number of a character of more bytes.
        const MORE: u64 = 1 << 8;
        let (pointer, byte) = (self.context.ptr_type(AddressSpace::default()), self.context.i8_type());
        let more = letter.get_type().const_int(MORE, false);
        let is_one = self.builder.build_int_compare(IntPredicate::ULT, letter, more, "")?;
        let (one, several, after) = (self.block("letter"), self.block("part"), self.block("after"));
        self.builder.build_conditional_branch(is_one, one, several)?;
        self.builder.position_at_end(one);
        let append_byte =
            self.runtime_function("sharp_text_append_byte", pointer.fn_type(&[pointer.into(), byte.into()], false));
        let own = self.builder.build_int_truncate(letter, byte, "")?;
        let with_one = self.called(append_byte, &[text.into(), own.into()])?;
        let from_one = self.current()?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(several);
        let [start, word] = self.character_bytes(letter)?;
        let with_several = self.called(append, &[text.into(), start.into(), word.into()])?;
        let from_several = self.current()?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        let longer = self.builder.build_phi(pointer, "")?;
        longer.add_incoming(&[(&with_one, from_one), (&with_several, from_several)]);

        Ok(longer.as_basic_value())
    }

    /// The text with the bytes of a part after it, of which most are one character of one byte.
    fn append_piece(
        &self,
        text: BasicValueEnum<'context>,
        start: PointerValue<'context>,
        word: IntValue<'context>,
        append: FunctionValue<'context>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let (integer, byte) = (self.context.i64_type(), self.context.i8_type());
        let length = self.text_length(word)?;
        let whole = |writer: &Self| writer.called(append, &[text.into(), start.into(), word.into()]);
        let pointer = self.context.ptr_type(AddressSpace::default());
        let signature = pointer.fn_type(&[pointer.into(), byte.into()], false);
        let append_byte = self.runtime_function("sharp_text_append_byte", signature);
        let one = |writer: &Self| {
            let byte = writer.builder.build_load(byte, start, "")?;
            writer.called(append_byte, &[text.into(), byte.into()])
        };
        if let Some(length) = length.get_zero_extended_constant() {
            return if length == 1 { one(self) } else { whole(self) };
        }
        let is_one = self.builder.build_int_compare(IntPredicate::EQ, length, integer.const_int(1, false), "")?;
        let (letter, part, after) = (self.block("letter"), self.block("part"), self.block("after"));
        self.builder.build_conditional_branch(is_one, letter, part)?;
        self.builder.position_at_end(letter);
        let with_letter = one(self)?;
        let from_letter = self.current()?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(part);
        let with_part = whole(self)?;
        let from_part = self.current()?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        let longer = self.builder.build_phi(pointer, "")?;
        longer.add_incoming(&[(&with_letter, from_letter), (&with_part, from_part)]);

        Ok(longer.as_basic_value())
    }

    /// Lets go of the parts, which no text is read from any more.
    pub(super) fn grew(&self, Grown(parts): Grown<'context>) -> Result<(), Failure> {
        for value in parts.owned {
            self.release(value)?;
        }

        Ok(())
    }

    /// The bytes of a text that are read where they are, with no object made of them: where they start and how many
    /// there are. They are those of a literal, or of a part of a text that a loop holds.
    fn in_place(&mut self, text: &'body Expression) -> Result<Option<[BasicValueEnum<'context>; 2]>, Failure> {
        Ok(match bare(text) {
            Expression::Text(bytes) => {
                let (start, length) = self.constant_bytes(bytes);

                Some([start.into(), length.into()])
            }
            Expression::Runtime("sharp_text_part", _, taken) if let [text, start, end] = taken.as_slice() => {
                if !self.is_at_hand(text) {
                    return Ok(None);
                }
                let measured = self.measured(text)?;
                let (text, _) = self.glance(text)?;
                let [start, end] = [self.value(start)?.into_int_value(), self.value(end)?.into_int_value()];
                let bytes = match measured {
                    Some([bytes, _]) => bytes,
                    None => self.text_words(text.into_pointer_value())?[0].into_int_value(),
                };
                let pointer = self.context.ptr_type(AddressSpace::default());
                let bytes = self.builder.build_int_to_ptr(bytes, pointer, "")?;
                // SAFETY: the part is inside the text.
                let first = unsafe { self.builder.build_in_bounds_gep(self.context.i8_type(), bytes, &[start], "")? };

                Some([first.into(), self.builder.build_int_nuw_sub(end, start, "")?.into()])
            }
            _ => None,
        })
    }

    /// Whether working out the end of a range writes nothing but the local that holds it.
    fn is_counted_in(&self, end: &Expression) -> bool {
        match end {
            Expression::Assign(_, value) => self.is_quiet(value),
            end => self.is_quiet(end),
        }
    }

    /// The bytes of the part of a text where the condition says that it is there, and else those of the text the call
    /// gives, which is kept: where they start, and how many there are with what is known of them.
    fn view(
        &mut self,
        condition: &'body Expression,
        part: &'body Expression,
        called: &'body Expression,
    ) -> Result<[BasicValueEnum<'context>; 2], Failure> {
        let (integer, pointer) = (self.context.i64_type(), self.context.ptr_type(AddressSpace::default()));
        let condition = self.condition(condition)?;
        let (yes, no, after) = (self.block("part"), self.block("other"), self.block("after"));
        self.builder.build_conditional_branch(condition, yes, no)?;
        self.builder.position_at_end(yes);
        let Some([start, length]) = self.in_place(part)? else {
            return Err(Failure::new("a part is not read in place"));
        };
        let length = self.part_word(length.into_int_value(), KNOWN)?;
        let read = self.current()?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(no);
        let given = self.value(called)?;
        let [bytes, word] = self.known_words(given.into_pointer_value())?;
        let bytes = self.builder.build_int_to_ptr(bytes.into_int_value(), pointer, "")?;
        let made = self.current()?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        let start_at = self.builder.build_phi(pointer, "")?;
        start_at.add_incoming(&[(&start, read), (&bytes, made)]);
        let length_of = self.builder.build_phi(integer, "")?;
        length_of.add_incoming(&[(&length, read), (&word, made)]);
        let held = self.builder.build_phi(pointer, "")?;
        held.add_incoming(&[(&pointer.const_null(), read), (&given, made)]);
        self.keep(held.as_basic_value());

        Ok([start_at.as_basic_value(), length_of.as_basic_value()])
    }

    /// Whether both texts hold the same bytes, where those of one are read in place.
    pub(super) fn equals_in_place(
        &mut self,
        one: &'body Expression,
        other: &'body Expression,
    ) -> Result<Option<IntValue<'context>>, Failure> {
        // Reading bytes in place does nothing else, so it can come after the other text is worked out.
        let is_literal = |text: &Expression| matches!(bare(text), Expression::Text(_));
        let is_part = |text: &Expression| matches!(bare(text), Expression::Runtime("sharp_text_part", _, taken) if self.is_at_hand(&taken[0]));
        let (read, text) = match (is_literal(one) || is_part(one), is_literal(other) || is_part(other)) {
            (true, true) => {
                let [Some([one, first]), Some([other, second])] = [self.in_place(one)?, self.in_place(other)?] else {
                    return Err(Failure::new("a text is not read in place"));
                };

                return self.same_bytes([one, other], [first, second]).map(Some);
            }
            (true, false) => (one, other),
            (false, true) => (other, one),
            (false, false) => return Ok(None),
        };
        let (value, lent) = if self.is_at_hand(text) { self.glance(text)? } else { self.lend(text)? };
        let Some([start, length]) = self.in_place(read)? else {
            return Err(Failure::new("a text is not read in place"));
        };
        let equal = if is_literal(read) {
            let object = value.into_pointer_value();
            let is_there = self.builder.build_is_not_null(object, "")?;
            let (before, there) = (self.current()?, self.block("there"));
            let after = self.block("after");
            self.builder.build_conditional_branch(is_there, there, after)?;
            self.builder.position_at_end(there);
            let [bytes, held] = self.text_words(object)?;
            let pointer = self.context.ptr_type(AddressSpace::default());
            let bytes = self.builder.build_int_to_ptr(bytes.into_int_value(), pointer, "")?;
            let same = self.same_bytes([bytes.into(), start], [held, length])?;
            let last = self.current()?;
            self.builder.build_unconditional_branch(after)?;
            self.builder.position_at_end(after);
            let equal = self.builder.build_phi(self.context.bool_type(), "")?;
            equal.add_incoming(&[(&self.context.bool_type().const_zero(), before), (&same, last)]);

            equal.as_basic_value().into_int_value()
        } else {
            let pointer = self.context.ptr_type(AddressSpace::default());
            let signature = self
                .context
                .bool_type()
                .fn_type(&[pointer.into(), pointer.into(), self.context.i64_type().into()], false);
            let is = self.runtime_function("sharp_text_is", signature);

            self.called(is, &[value.into(), start.into(), length.into()])?.into_int_value()
        };
        self.let_go(value, lent)?;

        Ok(Some(equal))
    }

    /// Whether the text starts, or ends, with the bytes, of which there is one or more.
    pub(super) fn has_at_its_end(
        &mut self,
        text: &'body Expression,
        bytes: &'body [u8],
        is_start: bool,
    ) -> Result<IntValue<'context>, Failure> {
        let (value, lent) = if self.is_at_hand(text) { self.glance(text)? } else { self.lend(text)? };
        let [start, held] = self.text_words(value.into_pointer_value())?.map(BasicValueEnum::into_int_value);
        let (other, length) = self.constant_bytes(bytes);
        let has_as_many = self.builder.build_int_compare(IntPredicate::UGE, held, length, "")?;
        let before = self.current()?;
        let (reads, after) = (self.block("reads"), self.block("after"));
        self.builder.build_conditional_branch(has_as_many, reads, after)?;
        self.builder.position_at_end(reads);
        let first = if is_start {
            start
        } else {
            let end = self.builder.build_int_add(start, held, "")?;

            self.builder.build_int_sub(end, length, "")?
        };
        let first = self.builder.build_int_to_ptr(first, self.context.ptr_type(AddressSpace::default()), "")?;
        let same = self.same_bytes([first.into(), other.into()], [length.into(), length.into()])?;
        let last = self.current()?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        let has = self.builder.build_phi(self.context.bool_type(), "")?;
        has.add_incoming(&[(&self.context.bool_type().const_zero(), before), (&same, last)]);
        self.let_go(value, lent)?;

        Ok(has.as_basic_value().into_int_value())
    }

    /// Whether as many bytes stand at both places, and are the same.
    fn same_bytes(
        &self,
        starts: [BasicValueEnum<'context>; 2],
        lengths: [BasicValueEnum<'context>; 2],
    ) -> Result<IntValue<'context>, Failure> {
        let [first, second] = lengths.map(BasicValueEnum::into_int_value);
        let as_long = self.builder.build_int_compare(IntPredicate::EQ, first, second, "")?;
        let before = self.current()?;
        let (reads, after) = (self.block("reads"), self.block("after"));
        self.builder.build_conditional_branch(as_long, reads, after)?;
        self.builder.position_at_end(reads);
        let pointer = self.context.ptr_type(AddressSpace::default());
        let word = self.context.i32_type();
        let signature = word.fn_type(&[pointer.into(), pointer.into(), self.context.i64_type().into()], false);
        let compare = self.runtime_function("bcmp", signature);
        let length = if first.is_const() { first } else { second };
        let order = self.called(compare, &[starts[0].into(), starts[1].into(), length.into()])?.into_int_value();
        let same = self.builder.build_int_compare(IntPredicate::EQ, order, word.const_zero(), "")?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        let equal = self.builder.build_phi(self.context.bool_type(), "")?;
        equal.add_incoming(&[(&self.context.bool_type().const_zero(), before), (&same, reads)]);

        Ok(equal.as_basic_value().into_int_value())
    }

    /// Where the bytes of the `string` start, and how many there are with what is known of them.
    fn known_words(&self, object: PointerValue<'context>) -> Result<[BasicValueEnum<'context>; 2], Failure> {
        let integer = self.context.i64_type();
        let [start, _] = self.text_words(object)?;
        let word = self.builder.build_struct_gep(layouts::string(self.context), object, 2, "")?;
        let word = self.builder.build_load(integer, word, "")?.into_int_value();
        let part = integer.const_int((!0 << layouts::TEXT_LENGTH) | KNOWN, false);

        Ok([start, self.builder.build_and(word, part, "")?.into()])
    }

    /// The word of a part of so many bytes, of which the bits of `known` say what is known.
    fn part_word(&self, length: IntValue<'context>, known: u64) -> Result<IntValue<'context>, Failure> {
        let integer = length.get_type();
        let word = self.builder.build_left_shift(length, integer.const_int(layouts::TEXT_LENGTH.into(), false), "")?;

        Ok(self.builder.build_or(word, integer.const_int(known, false), "")?)
    }

    pub(super) fn runtime_function(&self, name: &str, signature: FunctionType<'context>) -> FunctionValue<'context> {
        self.module.get_function(name).unwrap_or_else(|| self.module.add_function(name, signature, None))
    }

    /// The bytes of the character that the number holds, in memory of their own, and how many there are with what is
    /// known of them.
    fn character_bytes(&self, number: IntValue<'context>) -> Result<[BasicValueEnum<'context>; 2], Failure> {
        let integer = self.context.i64_type();
        let slot = self.array(integer.into(), &[number.into()])?;
        let word = |number: u64| integer.const_int(number, false);
        let is_below = |limit: u64| self.builder.build_int_compare(IntPredicate::ULT, number, word(limit), "");
        let of = |bytes: u64, known: u64| word((bytes << layouts::TEXT_LENGTH) | known);
        let mut length = of(4, layouts::TEXT_UTF8);
        for (limit, shorter) in
            [(1 << 24, of(3, layouts::TEXT_UTF8)), (1 << 16, of(2, layouts::TEXT_UTF8)), (1 << 8, of(1, KNOWN))]
        {
            length = self.builder.build_select(is_below(limit)?, shorter, length, "")?.into_int_value();
        }

        Ok([slot.into(), length.into()])
    }

    fn parts(&mut self, leaves: &[&'body Expression]) -> Result<Parts<'context>, Failure> {
        let (values, owned) = self.values_of(leaves)?;
        let words = self.words_of(&values)?;
        let are_bytes = values.iter().all(|value| !matches!(value, Value::Int(_) | Value::Padded(..)));
        let few = if are_bytes && values.len() <= PIECES { words.as_chunks().0 } else { &[] };
        let pieces = few.iter().zip(&values).map(|(words, value)| match value {
            Value::Letter(letter) => Piece::Letter(*letter),
            _ => Piece::Bytes(*words),
        });
        let pieces = pieces.collect();

        Ok(Parts { words, pieces, owned })
    }

    /// The parts of these words, two of each, in an array, and how many there are.
    fn listed(
        &self,
        words: &[BasicValueEnum<'context>],
    ) -> Result<(PointerValue<'context>, BasicMetadataValueEnum<'context>), Failure> {
        let integer = self.context.i64_type();
        let count = integer.const_int(words.len() as u64 / 2, false);

        Ok((self.array(integer.into(), words)?, count.into()))
    }

    /// Works each part out, and gives the objects to let go of after they are read, too.
    fn values_of(
        &mut self,
        leaves: &[&'body Expression],
    ) -> Result<(Vec<Value<'context>>, Vec<BasicValueEnum<'context>>), Failure> {
        let integer = self.context.i64_type();
        let mark = self.kept.len();
        let mut values = Vec::with_capacity(leaves.len());
        let reads =
            |leaf: &Expression| matches!(leaf, Expression::Text(_) | Expression::Runtime("sharp_text_part", ..));
        let glances = leaves.iter().all(|leaf| match leaf {
            Expression::IntToText(number) => self.is_quiet(number),
            Expression::Runtime(characters::WRITTEN, _, taken) => self.is_quiet(&taken[0]),
            leaf if let Some((number, _)) = padded(leaf) => self.is_quiet(number),
            leaf if let Some((condition, ..)) = views::view_of(leaf) => {
                matches!(condition, Expression::Runtime(_, _, taken) if taken.iter().all(|taken| self.is_counted_in(taken)))
            }
            leaf => reads(leaf) || self.is_quiet(leaf),
        });
        for leaf in leaves {
            if let Expression::IntToText(number) = leaf {
                values.push(Value::Int(self.value(number)?));
                continue;
            }
            if let Some((number, width)) = padded(leaf) {
                values.push(Value::Padded(self.value(number)?, width));
                continue;
            }
            if let Expression::Runtime(characters::WRITTEN, _, taken) = leaf {
                let number = self.value(&taken[0])?.into_int_value();
                values.push(Value::Letter(number));
                continue;
            }
            // Code that runs for a later part can write the field or the element that holds the text.
            let stays = |text: &Expression| matches!(text, Expression::Local(_)) || glances && self.is_at_hand(text);
            let is_read = |part: &Expression| match bare(part) {
                Expression::Runtime("sharp_text_part", _, taken) => stays(&taken[0]),
                _ => true,
            };
            if let Some((condition, part, called)) = views::view_of(leaf)
                && is_read(part)
            {
                values.push(Value::Bytes(self.view(condition, part, called)?));
                continue;
            }
            if is_read(leaf)
                && let Some([start, length]) = self.in_place(leaf)?
            {
                let word = match bare(leaf) {
                    Expression::Text(bytes) => integer.const_int(layouts::text_word(bytes), false),
                    _ => self.part_word(length.into_int_value(), 0)?,
                };
                values.push(Value::Bytes([start, word.into()]));
                continue;
            }
            let (value, lent) = if glances { self.glance(leaf)? } else { self.lend(leaf)? };
            if !lent {
                self.keep(value);
            }
            values.push(Value::Text(value.into_pointer_value()));
        }
        Ok((values, self.kept.split_off(mark)))
    }

    /// The two words of each part. A text's bytes stay where they are until it is let go of, so they are read once every
    /// part is worked out.
    fn words_of(&self, values: &[Value<'context>]) -> Result<Vec<BasicValueEnum<'context>>, Failure> {
        let integer = self.context.i64_type();
        let mut words = Vec::with_capacity(values.len() * 2);
        let words_at = |[start, length]: [BasicValueEnum<'context>; 2]| -> Result<_, Failure> {
            let start = self.builder.build_ptr_to_int(start.into_pointer_value(), integer, "")?;

            Ok([start.into(), length])
        };
        for value in values {
            match *value {
                Value::Text(text) => words.extend(self.known_words(text)?),
                Value::Bytes(bytes) => words.extend(words_at(bytes)?),
                Value::Letter(letter) => words.extend(words_at(self.character_bytes(letter)?)?),
                Value::Int(value) => words.extend([value, integer.const_int(INT, false).into()]),
                Value::Padded(value, width) => words.extend([value, integer.const_int(INT - width, false).into()]),
            }
        }

        Ok(words)
    }
}

/// The value that a call of one of the runtime's functions gives.
fn given_by(call: CallSiteValue<'_>) -> Result<BasicValueEnum<'_>, Failure> {
    call.try_as_basic_value().basic().ok_or(Failure::new("a runtime function gives no value"))
}

/// The words that a function of their kinds takes: those that are no constants.
fn given<'context>(words: &[BasicValueEnum<'context>]) -> impl Iterator<Item = BasicMetadataValueEnum<'context>> {
    words.iter().filter(|word| kind_of(**word).is_none()).map(|&word| word.into())
}

/// The word that says how long a part is, where the compiler knows it.
fn kind_of(word: BasicValueEnum<'_>) -> Option<u64> {
    word.into_int_value().get_zero_extended_constant()
}

/// The number that the part writes with zeros before it, and up to how many digits.
fn padded(part: &Expression) -> Option<(&Expression, u64)> {
    let Expression::Runtime("sharp_int_padded", _, taken) = part else {
        return None;
    };
    match taken.as_slice() {
        [number, Expression::Int(width @ 1..=WIDE)] => Some((number, width.unsigned_abs())),
        _ => None,
    }
}

fn bare(mut expression: &Expression) -> &Expression {
    while let Expression::At(_, inner) = expression {
        expression = inner;
    }

    expression
}

/// The parts of a `string` put together, those of a part that is put together itself among them.
fn flatten<'body>(part: &'body Expression, leaves: &mut Vec<&'body Expression>) {
    match part {
        Expression::At(_, inner)
            if matches!(**inner, Expression::Join(_) | Expression::At(..) | Expression::Local(_)) =>
        {
            flatten(inner, leaves);
        }
        Expression::Join(parts) => parts.iter().for_each(|part| flatten(part, leaves)),
        part => leaves.push(part),
    }
}

/// Whether working the part out writes the local.
fn writes(part: &Expression, local: Local) -> bool {
    let mut found = false;
    each(part, &mut |node| {
        super::borrow::changed_by(node, &mut |changed| found |= changed == local);
        // What stands before a part of a function that the caller took over only sets locals.
        found |= matches!(node, Node::Statement(statement)
            if !matches!(statement, Statement::Set(..) | Statement::Evaluate(_) | Statement::Inline(_)));
    });

    found
}
