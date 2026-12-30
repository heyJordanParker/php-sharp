//! How a program puts a `string` together, which the runtime does in one step from the parts.

use inkwell::values::BasicMetadataValueEnum;
use inkwell::values::BasicValueEnum;
use inkwell::values::PointerValue;

use super::Failure;
use super::Writer;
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
    owned: Vec<BasicValueEnum<'context>>,
}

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
        let longer = self.called(self.runtime.append, &[text.into(), parts.array.into(), parts.count])?;
        self.builder.build_store(slot, longer)?;
        for value in parts.owned {
            self.release(value)?;
        }

        Ok(true)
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

        Ok(Parts {
            array: self.array(integer.into(), &words)?,
            count: integer.const_int(values.len() as u64, false).into(),
            owned,
        })
    }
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
