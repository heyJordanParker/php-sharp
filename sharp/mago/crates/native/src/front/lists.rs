//! The members of a `List` of a `T?` that take or give one of its values, spec section 3. The list holds each value as
//! one of any type, so each is written over what reads and writes such a list by its index.

use mago_syntax::cst::Expression;
use mago_syntax::cst::PositionalArgument;

use super::Body;
use super::Concrete;
use super::Front;
use super::Unsupported;
use super::empty_list;
use super::is_empty;
use super::missing_index;
use super::outside;
use super::run_before;
use crate::mir;
use crate::mir::Element;
use crate::mir::Type;

/// The members [`Front::nullable_list_member`] writes.
pub(super) const MEMBERS: [&[u8]; 7] =
    [b"set", b"insert", b"removeAt", b"removeFirst", b"removeLast", b"contains", b"indexOf"];

impl<'program> Front<'program, '_> {
    /// The call of the member `name` of the list `list`, which `object` writes, with `arguments` in the order of its
    /// parameters, the second written first when `swapped`.
    #[expect(clippy::too_many_arguments, reason = "They are the parts of one call.")]
    pub(super) fn nullable_list_member(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'program>,
        name: &[u8],
        object: &Expression<'program>,
        list: mir::Expression,
        arguments: &[PositionalArgument<'program>],
        swapped: bool,
        null_safe: bool,
    ) -> Result<mir::Expression, Unsupported> {
        let then = |first, second| mir::Expression::Then(Box::new(first), Box::new(second));
        let when =
            |test, then, otherwise| mir::Expression::Conditional(Box::new(test), Box::new(then), Box::new(otherwise));
        let count = || Box::new(mir::Expression::Count(Box::new(list.clone())));
        let element = |at| mir::Expression::Index(Box::new(list.clone()), Box::new(at), Type::Mixed);
        let local = mir::Expression::Local;

        match (name, arguments) {
            (b"contains" | b"indexOf", [value]) => {
                if !self.holds_built_in(body, object) {
                    return self.refuse(expression, "A search of a `List` of these values");
                }
                let value = self.expression_as(body, value.value, Some(Type::Mixed))?;
                let wanted = mir::Expression::List(Element::Mixed, vec![value]);
                let at = mir::Expression::Runtime("sharp_list_index_of_mixed", Type::Int, vec![list, wanted]);
                let zero = Box::new(mir::Expression::Int(0));
                if name == b"contains" {
                    return Ok(mir::Expression::Binary(mir::Binary::GreaterOrEqual, Type::Int, Box::new(at), zero));
                }
                let found = body.temporary(Type::Int);
                let kept = Box::new(mir::Expression::Assign(found, Box::new(at)));
                let none = mir::Expression::Binary(mir::Binary::Less, Type::Int, kept, zero);

                Ok(when(none, mir::Expression::Null(Type::MaybeInt), mir::Expression::Some(Box::new(local(found)))))
            }
            (b"removeFirst" | b"removeLast", []) => {
                let place = self.changed(body, expression, object, null_safe)?;
                let held = body.temporary(Type::Int);
                let at = if name == b"removeFirst" {
                    mir::Expression::Int(0)
                } else {
                    let one = Box::new(mir::Expression::Int(1));
                    mir::Expression::Binary(mir::Binary::Subtract, Type::Int, count(), one)
                };
                let taken = body.temporary(Type::Mixed);
                let read = mir::Expression::Assign(taken, Box::new(element(local(held))));
                let removal =
                    mir::Expression::Mutate("sharp_list_remove_at_mixed", place, vec![local(held)], Some(Type::Bool));
                let removed =
                    then(mir::Expression::Assign(held, Box::new(at)), then(read, then(removal, local(taken))));

                let removed = when(is_empty(list), empty_list(Type::Mixed), removed);

                Ok(self.narrowed(body, expression, Type::Mixed, removed))
            }
            (b"removeAt", [at]) => {
                let place = self.changed(body, expression, object, null_safe)?;
                let held = body.temporary(Type::Int);
                let at = self.expression_as(body, at.value, Some(Type::Int))?;
                let past = outside(held, at, list.clone(), mir::Binary::GreaterOrEqual);
                let taken = body.temporary(Type::Mixed);
                let read = mir::Expression::Assign(taken, Box::new(element(local(held))));
                let removal =
                    mir::Expression::Mutate("sharp_list_remove_at_mixed", place, vec![local(held)], Some(Type::Bool));
                let removed = then(read, then(removal, local(taken)));
                let removed = when(past, missing_index(held, Type::Mixed), removed);

                let removed = when(is_empty(list), empty_list(Type::Mixed), removed);

                Ok(self.narrowed(body, expression, Type::Mixed, removed))
            }
            (b"set" | b"insert", [at, value]) => {
                let place = self.changed(body, expression, object, null_safe)?;
                let held = body.temporary(Type::Int);
                let at = self.expression_as(body, at.value, Some(Type::Int))?;
                let value = self.expression_as(body, value.value, Some(Type::Mixed))?;
                let (at, value) = if swapped { run_before(body, Type::Mixed, value, at) } else { (at, value) };
                let inserts = name == b"insert";
                let bound = if inserts { mir::Binary::Greater } else { mir::Binary::GreaterOrEqual };
                let past = outside(held, at, list.clone(), bound);
                let written = body.temporary(Type::Mixed);
                let kept = mir::Expression::Assign(written, Box::new(value));
                let write = |place| mir::Expression::SetElement(place, Box::new(local(held)), Box::new(local(written)));
                if inserts {
                    let room = mir::Expression::Mutate(
                        "sharp_list_insert_null_mixed",
                        place.clone(),
                        vec![local(held)],
                        Some(Type::Bool),
                    );
                    let inserted = then(kept, then(room, then(write(place), mir::Expression::Bool(true))));

                    return Ok(when(past, missing_index(held, Type::Bool), inserted));
                }
                let old = body.temporary(Type::Mixed);
                let read = mir::Expression::Assign(old, Box::new(element(local(held))));
                let replaced = then(kept, then(read, then(write(place), local(old))));

                let replaced = when(past, missing_index(held, Type::Mixed), replaced);

                Ok(self.narrowed(body, expression, Type::Mixed, replaced))
            }
            _ => self.refuse(expression, "This method of a `List` of `Any?`"),
        }
    }

    /// Whether `object` is a `List` of an `int?`, a `float?`, a `bool?`, a `string?` or a value of any type, which
    /// are searched by PHP's `===`.
    fn holds_built_in(&self, body: &Body<'_>, object: &Expression<'_>) -> bool {
        let found = self.concrete(self.checked.types().expression_type(object), body.arguments);
        let Some(Concrete::List(element)) = found else {
            return false;
        };

        element.slot() == Type::Mixed
            || matches!(
                *element,
                Concrete::Nullable(held)
                    if matches!(*held, Concrete::Value(Type::Int | Type::Float | Type::Bool | Type::Text))
            )
    }
}
