//! The writes that put an element of a `List` where another value is, and that value where the element was. Both keep
//! the holder they have, so nothing is counted.
//!
//! `const next = heap[at]; heap[at] = held; held = next;` exchanges an element and a local, and
//! `const one = list[i]; list[i] = list[j]; list[j] = one;` exchanges two elements, as a sort or a heap does.

use inkwell::values::PointerValue;

use super::Failure;
use super::Writer;
use super::lists::held_as;
use super::value_type;
use crate::mir::Expression;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Statement;
use crate::mir::Type;

/// How many statements write an exchange.
pub(super) const STATEMENTS: usize = 3;

/// An element, and what it is exchanged with.
pub(super) struct Exchange<'body> {
    place: &'body Place,
    index: &'body Expression,
    kind: Type,
    other: Other<'body>,
}

enum Other<'body> {
    Local(Local),
    Element(&'body Expression),
}

impl Exchange<'_> {
    /// The local that is given the element.
    pub(super) const fn local(&self) -> Option<Local> {
        match self.other {
            Other::Local(local) => Some(local),
            Other::Element(_) => None,
        }
    }
}

impl<'body> Writer<'_, '_, 'body> {
    /// The exchange the first of the statements write.
    pub(super) fn exchanged(&self, statements: &'body [Statement]) -> Option<Exchange<'body>> {
        let [Statement::Set(held, read), Statement::Evaluate(write), last, ..] = statements else {
            return None;
        };
        let (Expression::Index(source, from, kind), Expression::SetElement(place, index, value)) =
            (bare(read), bare(write))
        else {
            return None;
        };
        let is_last = |value: &'body Expression| {
            let value = bare(value);

            *value == Expression::Local(*held) && self.ends.moves.contains(&std::ptr::from_ref(value))
        };
        if !kind.is_counted() || !is_read_of(place, source) || !is_same(index, from) {
            return None;
        }
        let other = match (bare(value), last) {
            (Expression::Local(local), Statement::Set(set, next)) if set == local && is_last(next) => {
                Other::Local(*local)
            }
            (Expression::Local(local), Statement::Evaluate(assigned)) => match bare(assigned) {
                Expression::Assign(set, next) if set == local && is_last(next) => Other::Local(*local),
                _ => return None,
            },
            (Expression::Index(source, other, of), Statement::Evaluate(write)) => match bare(write) {
                Expression::SetElement(to, index, next)
                    if of == kind
                        && is_read_of(place, source)
                        && is_read_of(to, source)
                        && is_same(index, other)
                        && is_last(next) =>
                {
                    Other::Element(other)
                }
                _ => return None,
            },
            _ => return None,
        };
        if let Other::Local(local) = other
            && (self.types.get(local.0) != Some(kind) || self.lender.as_ref().is_some_and(|lender| lender.local(local)))
        {
            return None;
        }

        // A change in statics runs under their lock, which only the whole write takes.
        if self.shared_place(place).is_some() {
            return None;
        }

        Some(Exchange { place, index, kind: *kind, other })
    }

    pub(super) fn exchange(&mut self, exchange: &Exchange<'body>) -> Result<(), Failure> {
        let kind = value_type(self.context, exchange.kind);
        let (object, slot) = self.place(exchange.place)?;
        let mark = self.kept.len();
        if let Some(object) = object {
            self.keep(object);
        }
        let mut indexes = vec![self.value(exchange.index)?.into_int_value()];
        if let Other::Element(other) = exchange.other {
            indexes.push(self.value(other)?.into_int_value());
        }
        let list = self.list_in(slot, exchange.place)?;
        let (_, length) = self.elements(list)?;
        for index in &indexes {
            self.within(*index, length)?;
        }
        self.kept.truncate(mark);
        let list = self.changing(slot, exchange.place, held_as(kind.const_zero()), false)?;
        let (start, _) = self.elements(list)?;
        let elements = indexes
            .into_iter()
            // SAFETY: each index is one the list has.
            .map(|index| unsafe { self.builder.build_in_bounds_gep(kind, start, &[index], "") })
            .collect::<Result<Vec<PointerValue<'_>>, _>>()?;
        let element = self.load_element(kind, elements[0])?;
        match exchange.other {
            Other::Local(local) => {
                let held = self.load(local.0)?;
                self.store_element(elements[0], held)?;
                self.builder.build_store(self.locals[local.0], element)?;
            }
            Other::Element(_) => {
                let other = self.load_element(kind, elements[1])?;
                self.store_element(elements[0], other)?;
                self.store_element(elements[1], element)?;
            }
        }
        if let Some(object) = object {
            self.release(object)?;
        }

        Ok(())
    }
}

fn bare(mut expression: &Expression) -> &Expression {
    while let Expression::At(_, inner) = expression {
        expression = inner;
    }

    expression
}

/// Whether the expression reads what the place holds.
fn is_read_of(place: &Place, read: &Expression) -> bool {
    match (place, bare(read)) {
        (Place::Local(local), Expression::Local(read)) => local == read,
        (Place::Field(object, class, index), Expression::Field(of, from, at)) => {
            (class, index) == (from, at) && is_same(object, of)
        }
        (Place::Element(outer, index), Expression::Index(list, at, _)) => is_read_of(outer, list) && is_same(index, at),
        _ => false,
    }
}

/// Whether both give the same, where they read locals, fields and numbers alone.
fn is_same(first: &Expression, second: &Expression) -> bool {
    match (bare(first), bare(second)) {
        (Expression::Assign(_, first), second) => is_same(first, second),
        (Expression::Local(first), Expression::Local(second)) => first == second,
        (Expression::Int(first), Expression::Int(second)) => first == second,
        (Expression::Field(object, class, index), Expression::Field(of, from, at)) => {
            (class, index) == (from, at) && is_same(object, of)
        }
        (Expression::Binary(operator, kind, a, b), Expression::Binary(other, of, c, d)) => {
            (operator, kind) == (other, of) && is_same(a, c) && is_same(b, d)
        }
        _ => false,
    }
}
