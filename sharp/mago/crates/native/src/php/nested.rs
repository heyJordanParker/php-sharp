//! A write into an array that another array holds, and `+=` and its like on an entry.

use mago_syntax::cst::Access;
use mago_syntax::cst::AssignmentOperator;
use mago_syntax::cst::Expression;
use mago_syntax::cst::UnaryPostfixOperator;
use mago_syntax::cst::UnaryPrefixOperator;
use mago_syntax::cst::Variable;

use super::ARRAY;
use super::Body;
use super::Front;
use super::Unsupported;
use super::assign;
use super::boxed;
use super::operators;
use super::reference;
use crate::mir;
use crate::mir::Type;

/// The entries on the way to a write: each one, its array and its key, the one nearest the variable or property first.
type Levels<'write, 'arena> = Vec<(&'write Expression<'arena>, &'write Expression<'arena>, &'write Expression<'arena>)>;

/// An entry on the way, taken into a local: the place of its array, the array, its key and the local.
type Taken<'write, 'arena> = (mir::Place, &'write Expression<'arena>, mir::Expression, mir::Local);

/// A write to an entry of an array that a variable or a property holds, however deep.
struct Nested<'write, 'arena> {
    levels: Levels<'write, 'arena>,
    /// The key the write itself names, which an append has none of.
    key: Option<&'write Expression<'arena>>,
    value: Option<&'write Expression<'arena>>,
    /// Whether the value runs only where the target is not there, as `??=` has it.
    lazy: bool,
    target: &'write Expression<'arena>,
    /// What `+=` and its like or `++` combine the entry with, none inside for `.=`.
    combined: Option<Option<mir::Binary>>,
}

fn nested<'write, 'arena>(expression: &'write Expression<'arena>) -> Option<Nested<'write, 'arena>> {
    let (target, value, lazy, combined) = match expression {
        Expression::Assignment(assignment) => {
            let lazy = matches!(assignment.operator, AssignmentOperator::Coalesce(_));
            // A reference is bound to the entry, and no value runs.
            let value = (!reference::binds_reference(expression)).then_some(assignment.rhs);

            (assignment.lhs, value, lazy, operators::compound(&assignment.operator))
        }
        Expression::UnaryPostfix(unary) => match unary.operator {
            UnaryPostfixOperator::PostIncrement(_) => (unary.operand, None, false, Some(Some(mir::Binary::Add))),
            UnaryPostfixOperator::PostDecrement(_) => (unary.operand, None, false, Some(Some(mir::Binary::Subtract))),
        },
        Expression::UnaryPrefix(unary) => match unary.operator {
            UnaryPrefixOperator::PreIncrement(_) => (unary.operand, None, false, Some(Some(mir::Binary::Add))),
            UnaryPrefixOperator::PreDecrement(_) => (unary.operand, None, false, Some(Some(mir::Binary::Subtract))),
            _ => return None,
        },
        _ => return None,
    };
    let (levels, key) = levels(target)?;

    Some(Nested { levels, key, value, lazy, target, combined })
}

/// The entries on the way to an entry of a variable's or a property's array, and the key the target itself names.
fn levels<'write, 'arena>(
    target: &'write Expression<'arena>,
) -> Option<(Levels<'write, 'arena>, Option<&'write Expression<'arena>>)> {
    let (mut held, key) = match target {
        Expression::ArrayAccess(access) => (access.array, Some(access.index)),
        Expression::ArrayAppend(append) => (append.array, None),
        _ => return None,
    };
    let mut levels = Vec::new();
    while let Expression::ArrayAccess(access) = held {
        levels.push((held, access.array, access.index));
        held = access.array;
    }
    levels.reverse();

    steady(held).then_some((levels, key))
}

/// The append nearest the variable or property that an entry is written inside, with the keys written inside it, the
/// outermost first. None for a key is an append.
fn appended_on_the_way<'write, 'arena>(
    target: &'write Expression<'arena>,
) -> Option<(&'write Expression<'arena>, Vec<Option<&'write Expression<'arena>>>)> {
    let mut held = target;
    let mut steps = Vec::new();
    let mut found = None;
    loop {
        let (array, key) = match held {
            Expression::ArrayAccess(access) => (access.array, Some(access.index)),
            Expression::ArrayAppend(append) => (append.array, None),
            _ => return found,
        };
        if key.is_none() && !steps.is_empty() {
            found = Some((held, steps.clone()));
        }
        // A key that runs code would run out of its order.
        if key.is_some_and(|key| !matches!(key, Expression::Literal(_) | Expression::Variable(_))) {
            return found;
        }
        steps.push(key);
        held = array;
    }
}

/// Whether naming the variable or property runs no code.
fn steady(root: &Expression<'_>) -> bool {
    match root {
        Expression::Variable(Variable::Direct(_)) | Expression::Access(Access::StaticProperty(_)) => true,
        Expression::Access(Access::Property(access)) => steady(access.object),
        _ => false,
    }
}

impl Front<'_> {
    /// The statement an expression runs for what it writes. An entry on the way to a write is taken into a local of
    /// its own, which the write changes, and put back, so no array is copied.
    pub(super) fn written_effect(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
    ) -> Result<mir::Statement, Unsupported> {
        // A text's writes reach any depth by themselves.
        if let Expression::Assignment(assignment) = expression
            && assignment.operator.is_assign()
            && !self.script
            && appended_on_the_way(assignment.lhs).is_some()
        {
            let value = self.value_of(body, assignment.rhs, Type::Mixed)?;
            let mut ran = Vec::new();
            self.written_to(body, assignment.lhs, value, &mut ran)?;

            return Ok(mir::Statement::If { condition: mir::Expression::Bool(true), then: ran, otherwise: Vec::new() });
        }
        let Some(write) = nested(expression).filter(|_| !self.script) else {
            return self.effect(body, expression);
        };
        if write.levels.is_empty() && !self.combines(body, &write)? {
            return self.effect(body, expression);
        }
        let mut ran = Vec::new();
        // Each key runs once, in the order it is written, and so does the value, before an entry is taken.
        let keys = write.levels.iter().map(|level| level.2).chain(write.key);
        let mut held = self.held_first(body, keys.chain(write.value.filter(|_| !write.lazy)), &mut ran)?;
        let taken = self.take(body, &write.levels, &mut ran, &mut held)?;
        // The new value is worked out while every entry still holds its old one, which an error there leaves.
        let written = match write.combined {
            Some(operator) => self.entry_combined(body, expression, &write, operator, &mut ran)?,
            None => None,
        };
        // With the local its only holder the write copies nothing. A `??=` may not write, so it leaves the entry.
        if !write.lazy {
            self.null_taken(body, &taken, &mut ran)?;
        }
        ran.push(match written {
            Some(written) => written,
            None => self.effect(body, expression)?,
        });
        self.put_back(body, taken, &mut ran);
        for place in held {
            body.held.remove(&place);
        }

        Ok(mir::Statement::If { condition: mir::Expression::Bool(true), then: ran, otherwise: Vec::new() })
    }

    /// A reference to an entry of an array that another array holds, which is taken into a local, changed, and put
    /// back. None where the entry is not one of an array on the way.
    pub(super) fn referenced_nested(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        (target, source): (&Expression<'_>, &Expression<'_>),
    ) -> Result<Option<mir::Statement>, Unsupported> {
        let entry =
            if matches!(target, Expression::ArrayAccess(_) | Expression::ArrayAppend(_)) { target } else { source };
        let found = levels(entry).filter(|(levels, _)| !self.script && !levels.is_empty());
        let Some((levels, key)) = found else {
            return Ok(None);
        };
        let mut ran = Vec::new();
        let keys = levels.iter().map(|level| level.2).chain(key);
        let mut held = self.held_first(body, keys, &mut ran)?;
        let taken = self.take(body, &levels, &mut ran, &mut held)?;
        self.null_taken(body, &taken, &mut ran)?;
        ran.push(self.referenced_entry(body, expression, target, source)?);
        self.put_back(body, taken, &mut ran);
        for place in held {
            body.held.remove(&place);
        }

        Ok(Some(mir::Statement::If { condition: mir::Expression::Bool(true), then: ran, otherwise: Vec::new() }))
    }

    /// `unset` of an entry of an array that another array holds, which does nothing where the way to it is not there.
    /// None for any other `unset`.
    pub(super) fn nested_unset(
        &mut self,
        body: &mut Body,
        value: &Expression<'_>,
    ) -> Result<Option<mir::Statement>, Unsupported> {
        let found = levels(value).filter(|(levels, _)| !self.script && !levels.is_empty());
        let (Some((levels, Some(key))), Expression::ArrayAccess(access)) = (found, value) else {
            return Ok(None);
        };
        let mut ran = Vec::new();
        let keys = levels.iter().map(|level| level.2).chain(Some(key));
        let mut held = self.held_first(body, keys, &mut ran)?;
        let Some(there) = self.quiet_read(body, access.array)? else {
            return Ok(None);
        };
        let mut within = Vec::new();
        let taken = self.take(body, &levels, &mut within, &mut held)?;
        self.null_taken(body, &taken, &mut within)?;
        let place = self.array_place(body, access.array)?;
        let key = self.value_of(body, key, Type::Mixed)?;
        self.offsets(&[b"offsetunset"]);
        let unset = mir::Expression::Mutate("sharp_offset_unset", Box::new(place), vec![key], None);
        within.push(mir::Statement::Evaluate(unset));
        self.put_back(body, taken, &mut within);
        for place in held {
            body.held.remove(&place);
        }
        let missing = mir::Expression::IsNull(Box::new(there));
        let condition = mir::Expression::Unary(mir::Unary::Not, Box::new(missing));
        ran.push(mir::Statement::If { condition, then: within, otherwise: Vec::new() });

        Ok(Some(mir::Statement::If { condition: mir::Expression::Bool(true), then: ran, otherwise: Vec::new() }))
    }

    /// Writes a value to an entry that other entries hold, or that an append on the way makes. False for any other
    /// target.
    pub(super) fn written_nested(
        &mut self,
        body: &mut Body,
        target: &Expression<'_>,
        value: mir::Expression,
        written: &mut Vec<mir::Statement>,
    ) -> Result<bool, Unsupported> {
        if self.script {
            return Ok(false);
        }
        // What an append makes is new, so it is built whole and then appended.
        if let Some((append, steps)) = appended_on_the_way(target) {
            let mut built = value;
            for step in steps {
                let array = body.temporary((Type::Array, None));
                written.push(mir::Statement::Set(array, mir::Expression::ArrayOf(Vec::new())));
                let place = mir::Place::Local(array);
                written.push(match step {
                    Some(key) => {
                        let key = self.value_of(body, key, Type::Mixed)?;
                        mir::Statement::ArraySet(place, key, built)
                    }
                    None => mir::Statement::ArrayPush(place, built),
                });
                built = boxed(Type::Array, mir::Expression::Local(array));
            }
            self.written_to(body, append, built, written)?;

            return Ok(true);
        }
        let array = match target {
            Expression::ArrayAccess(access) => access.array,
            Expression::ArrayAppend(append) => append.array,
            _ => return Ok(false),
        };
        // An array already taken into a local is written as any local is.
        let found = levels(target).filter(|_| !body.held.contains_key(&assign::place_of(array)));
        let Some((levels, key)) = found.filter(|(levels, _)| !levels.is_empty()) else {
            return Ok(false);
        };
        let local = body.temporary((Type::Mixed, None));
        written.push(mir::Statement::Set(local, value));
        let keys = levels.iter().map(|level| level.2).chain(key);
        let mut held = self.held_first(body, keys, written)?;
        let taken = self.take(body, &levels, written, &mut held)?;
        self.null_taken(body, &taken, written)?;
        let place = self.array_place(body, array)?;
        let key = key.map(|key| self.value_of(body, key, Type::Mixed)).transpose()?;
        written.push(self.entry_written(body, place, key, mir::Expression::Local(local)));
        self.put_back(body, taken, written);
        for place in held {
            body.held.remove(&place);
        }

        Ok(true)
    }

    /// Runs each part that is no literal into a local, once.
    fn held_first<'part, 'arena>(
        &mut self,
        body: &mut Body,
        parts: impl Iterator<Item = &'part Expression<'arena>>,
        ran: &mut Vec<mir::Statement>,
    ) -> Result<Vec<(u32, u32)>, Unsupported>
    where
        'arena: 'part,
    {
        let mut held = Vec::new();
        for part in parts {
            if !matches!(part, Expression::Literal(_)) && !body.held.contains_key(&assign::place_of(part)) {
                held.push(self.hold(body, part, ran)?);
            }
        }

        Ok(held)
    }

    /// Reads each entry on the way into a local of its own, which reads of the entry then give.
    fn take<'write, 'arena>(
        &mut self,
        body: &mut Body,
        levels: &Levels<'write, 'arena>,
        ran: &mut Vec<mir::Statement>,
        held: &mut Vec<(u32, u32)>,
    ) -> Result<Vec<Taken<'write, 'arena>>, Unsupported> {
        let mut taken = Vec::new();
        for &(entry, array, index) in levels {
            let place = self.array_place(body, array)?;
            let key = self.value_of(body, index, Type::Mixed)?;
            let holds = self.held_quietly(body, array)?;
            let from = mir::Expression::Text(self.classes[self.class].full.to_vec());
            let passed = vec![holds, mir::Expression::Bool(false), key.clone(), from];
            let local = body.temporary((Type::Mixed, None));
            let read = mir::Expression::Runtime("sharp_look_step", Type::Mixed, passed);
            ran.push(mir::Statement::Set(local, read));
            body.held.insert(assign::place_of(entry), (local, Type::Mixed));
            held.push(assign::place_of(entry));
            taken.push((place, array, key, local));
        }

        Ok(taken)
    }

    /// Puts null where each taken entry was, so its local is the only holder.
    fn null_taken(
        &mut self,
        body: &mut Body,
        taken: &[Taken<'_, '_>],
        ran: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        for (place, array, key, _) in taken {
            let null = mir::Expression::Null(Type::Mixed);
            let emptied = self.entry_written(body, place.clone(), Some(key.clone()), null);
            if !self.untyped_place(body, place) {
                ran.push(emptied);
                continue;
            }
            // An object's own `offsetSet` is not to see the null.
            let holds = self.held_quietly(body, array)?;
            let tested = vec![holds, mir::Expression::Int(ARRAY.cast_signed())];
            let condition = mir::Expression::Given("sharp_is_type", Type::Bool, tested);
            ran.push(mir::Statement::If { condition, then: vec![emptied], otherwise: Vec::new() });
        }

        Ok(())
    }

    /// The array a write goes into, read with no warning where it is a variable that holds nothing yet.
    fn held_quietly(&mut self, body: &mut Body, array: &Expression<'_>) -> Result<mir::Expression, Unsupported> {
        if let Expression::Variable(Variable::Direct(variable)) = array
            && self.is_unsettled(variable.name)
            && !body.held.contains_key(&assign::place_of(array))
            && let Some(&local) = body.names.get(variable.name)
        {
            return Ok(mir::Expression::Local(local));
        }

        self.value_of(body, array, Type::Mixed)
    }

    fn put_back(&mut self, body: &Body, taken: Vec<Taken<'_, '_>>, ran: &mut Vec<mir::Statement>) {
        for (place, _, key, local) in taken.into_iter().rev() {
            ran.push(self.entry_written(body, place, Some(key), mir::Expression::Local(local)));
        }
    }

    /// Whether the write of an entry of a variable's or a property's array reads the entry first and works out its new
    /// value here. `++` on an array of a declared type adds in place by itself.
    fn combines(&mut self, body: &mut Body, write: &Nested<'_, '_>) -> Result<bool, Unsupported> {
        let in_place = write.value.is_none() && write.combined == Some(Some(mir::Binary::Add));
        match (write.combined, write.target) {
            (Some(_), Expression::ArrayAccess(access)) if in_place => {
                let place = self.array_place(body, access.array)?;

                Ok(self.untyped_place(body, &place))
            }
            (combined, _) => Ok(combined.is_some()),
        }
    }

    /// Works out the entry's new value in `ran`, and gives the statement that writes it.
    fn entry_combined(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        write: &Nested<'_, '_>,
        operator: Option<mir::Binary>,
        ran: &mut Vec<mir::Statement>,
    ) -> Result<Option<mir::Statement>, Unsupported> {
        let Expression::ArrayAccess(access) = write.target else {
            return Ok(None);
        };
        let current = self.value(body, write.target)?;
        let operand = match write.value {
            Some(value) => self.value(body, value)?,
            None => (mir::Expression::Int(1), Type::Int),
        };
        let (value, kind) = self.combined(expression, operator, current, operand)?;
        let local = body.temporary((Type::Mixed, None));
        ran.push(mir::Statement::Set(local, boxed(kind, value)));
        let place = self.array_place(body, access.array)?;
        let key = self.value_of(body, access.index, Type::Mixed)?;

        Ok(Some(self.entry_written(body, place, Some(key), mir::Expression::Local(local))))
    }
}
