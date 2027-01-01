//! Where the elements of a list start and how many there are, read once before a loop that leaves the list as it is.
//!
//! `for (const item of this.items)` asks for both at every turn. The body may add to another list or call other code, and
//! LLVM then reads them again each time, because it can't tell that nothing there changes this one. The program's own
//! code can: a list that a local or a field holds changes only through that place, as every other holder has it copied
//! first.

use inkwell::values::IntValue;
use inkwell::values::PointerValue;

use super::Failure;
use super::Writer;
use super::borrow::Written;
use super::borrow::changed_by;
use super::steady::Kills;
use crate::mir::Binary;
use crate::mir::Expression;
use crate::mir::Local;
use crate::mir::Statement;
use crate::walk::Node;
use crate::walk::each;
use crate::walk::each_in;

/// A list by the place that holds it, with where its elements start and how many there are.
pub(super) type Kept<'context, 'body> = (&'body Expression, PointerValue<'context>, IntValue<'context>);

pub(super) fn bare(mut expression: &Expression) -> &Expression {
    while let Expression::At(_, inner) = expression {
        expression = inner;
    }

    expression
}

/// Whether both read the same place, which is a local, or a field or a part that is reached from one.
pub(super) fn is_same(one: &Expression, other: &Expression) -> bool {
    match (bare(one), bare(other)) {
        (Expression::Local(one), Expression::Local(other)) => one == other,
        (Expression::Field(one, class, field), Expression::Field(other, of, at)) => {
            (class, field) == (of, at) && is_same(one, other)
        }
        (Expression::Part(one, part), Expression::Part(other, at)) => part == at && is_same(one, other),
        _ => false,
    }
}

/// The local that the place is reached from, once each field on the way is `found`.
pub(super) fn root(place: &Expression, found: &mut Vec<(usize, usize)>) -> Option<Local> {
    match bare(place) {
        Expression::Local(local) => Some(*local),
        Expression::Field(object, class, index) => {
            found.push((class.0, *index));
            root(object, found)
        }
        Expression::Part(whole, _) => root(whole, found),
        _ => None,
    }
}

/// The lists that the condition counts whenever it is asked.
fn counted<'body>(condition: &'body Expression, found: &mut Vec<&'body Expression>) {
    match bare(condition) {
        Expression::And(first, _) | Expression::Or(first, _) => counted(first, found),
        Expression::Binary(operator, _, one, other) if !matches!(operator, Binary::Divide | Binary::Remainder) => {
            counted(one, found);
            counted(other, found);
        }
        Expression::Count(list) => found.push(list),
        _ => {}
    }
}

/// The lists that the condition of the loop counts, and that no turn changes.
fn unchanged<'body>(
    condition: &'body Expression,
    body: &[Statement],
    step: &[Statement],
    kills: &Kills,
) -> Vec<&'body Expression> {
    let mut lists = Vec::new();
    counted(condition, &mut lists);
    if !lists.is_empty() {
        retain_unchanged(&mut lists, condition, body, step, kills);
    }

    lists
}

/// Whether no turn of the loop changes the list, which is a local or is reached from one.
pub(super) fn stays(
    list: &Expression,
    condition: &Expression,
    body: &[Statement],
    step: &[Statement],
    kills: &Kills,
) -> bool {
    let mut lists = vec![list];
    retain_unchanged(&mut lists, condition, body, step, kills);

    !lists.is_empty()
}

fn retain_unchanged(
    lists: &mut Vec<&Expression>,
    condition: &Expression,
    body: &[Statement],
    step: &[Statement],
    kills: &Kills,
) {
    let (mut locals, mut changes) = (Vec::new(), Some(Written::new()));
    let mut look = |node: Node<'_>| {
        changed_by(node, &mut |local| locals.push(local));
        kills.add(node, &mut changes);
    };
    each(condition, &mut look);
    each_in(body, &mut look);
    each_in(step, &mut look);
    lists.retain(|list| {
        let mut fields = Vec::new();
        let root = root(list, &mut fields);

        root.is_some_and(|local| !locals.contains(&local))
            && !fields.iter().any(|&(class, index)| kills.is_among(&changes, class, index))
    });
}

impl<'context, 'body> Writer<'context, '_, 'body> {
    /// Reads where the elements of each list are that the loop counts and leaves as it is.
    pub(super) fn keep_lists(
        &mut self,
        condition: &'body Expression,
        body: &'body [Statement],
        step: &'body [Statement],
    ) -> Result<(), Failure> {
        let is_paused = |function: &crate::mir::Function| function.asynchronous || function.yields.is_some();
        if self.body.is_none_or(is_paused) {
            return Ok(());
        }
        for list in unchanged(condition, body, step, self.kills) {
            if self.kept_list(list).is_some() || !self.is_at_hand(list) {
                continue;
            }
            let (object, _) = self.glance(list)?;
            let (start, length) = self.elements(object.into_pointer_value())?;
            self.kept_lists.push((list, start, length));
        }

        Ok(())
    }

    /// Where the elements of the list start and how many there are, where a loop around this read both.
    pub(super) fn kept_list(&self, list: &Expression) -> Option<(PointerValue<'context>, IntValue<'context>)> {
        self.kept_lists.iter().find(|(kept, ..)| is_same(kept, list)).map(|(_, start, length)| (*start, *length))
    }
}
