//! How a program puts a `string` together, which the runtime does in one step from the parts.

use inkwell::AddressSpace;
use inkwell::values::BasicMetadataValueEnum;
use inkwell::values::BasicValueEnum;
use inkwell::values::PointerValue;

use super::Failure;
use super::Writer;
use super::memory::Memory;
use crate::mir::Expression;
use crate::mir::Local;
use crate::walk::Node;
use crate::walk::each;

/// What a part has in place of a length where it is an `int`, as sharp/runtime reads it.
const INT: u64 = u64::MAX;

/// Parts worked out for the runtime: where they are, how many, and the objects to let go of after it read them.
struct Parts<'context> {
    array: PointerValue<'context>,
    count: BasicMetadataValueEnum<'context>,
    /// Where the bytes of the only one start and how many there are, unless it is an `int`.
    only: Option<[BasicValueEnum<'context>; 2]>,
    owned: Vec<BasicValueEnum<'context>>,
}

/// The parts that a text in a slot grows by.
pub(super) struct Grown<'context>(Parts<'context>);

impl<'context, 'body> Writer<'context, '_, 'body> {
    pub(super) fn join(&mut self, parts: &'body [Expression]) -> Result<BasicValueEnum<'context>, Failure> {
        let mut leaves = Vec::new();
        for part in parts {
            flatten(part, &mut leaves);
        }
        let parts = self.parts(&leaves)?;
        let joined = self.called(self.runtime.join, &[parts.array.into(), parts.count])?;
        for value in parts.owned {
            self.release(value)?;
        }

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
        let parts = self.parts(more)?;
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

        Ok(Some(Grown(self.parts(more)?)))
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
        let Some([start, length]) = parts.only else {
            return self.called(self.runtime.append, &[text.into(), parts.array.into(), parts.count]);
        };
        let (name, pointer) = ("sharp_text_append_one", self.context.ptr_type(AddressSpace::default()));
        let signature = pointer.fn_type(&[pointer.into(), pointer.into(), length.get_type().into()], false);
        let append = self.module.get_function(name).unwrap_or_else(|| self.module.add_function(name, signature, None));
        let start = self.builder.build_int_to_ptr(start.into_int_value(), pointer, "")?;

        self.called(append, &[text.into(), start.into(), length.into()])
    }

    /// Lets go of the parts, which no text is read from any more.
    pub(super) fn grew(&self, Grown(parts): Grown<'context>) -> Result<(), Failure> {
        for value in parts.owned {
            self.release(value)?;
        }

        Ok(())
    }

    fn parts(&mut self, leaves: &[&'body Expression]) -> Result<Parts<'context>, Failure> {
        let integer = self.context.i64_type();
        let mark = self.kept.len();
        let mut values = Vec::with_capacity(leaves.len());
        let glances = leaves.iter().all(|leaf| match leaf {
            Expression::IntToText(number) => self.is_quiet(number),
            leaf => self.is_quiet(leaf),
        });
        for leaf in leaves {
            if let Expression::IntToText(number) = leaf {
                values.push(self.value(number)?);
                continue;
            }
            let (value, lent) = if glances { self.glance(leaf)? } else { self.lend(leaf)? };
            if !lent {
                self.keep(value);
            }
            values.push(value);
        }
        let owned = self.kept.split_off(mark);
        // A text's bytes stay where they are until it is let go of, so they are read once every part is worked out.
        let mut words = Vec::with_capacity(values.len() * 2);
        for value in &values {
            match value {
                BasicValueEnum::PointerValue(text) => words.extend(self.text_words(*text)?),
                value => words.extend([*value, integer.const_int(INT, false).into()]),
            }
        }

        let only = match (words.as_slice(), values.as_slice()) {
            (&[start, length], [BasicValueEnum::PointerValue(_)]) => Some([start, length]),
            _ => None,
        };

        Ok(Parts {
            only,
            array: self.array(integer.into(), &words)?,
            count: integer.const_int(values.len() as u64, false).into(),
            owned,
        })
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
        found |= matches!(node, Node::Statement(_));
    });

    found
}
