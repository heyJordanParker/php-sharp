//! Writes the text that a small function gives where a longer text takes it.
//!
//! `` `${padded(hours, 2)}:${padded(minutes, 2)}` `` made a text for each part, which the longer one then copied. Where
//! all a function does is write a text from numbers and texts, those go into the longer text one by one, as the
//! arguments of Rust's `format!` do. A number that is padded, as `{:02}` has it, is one step of its own.

use super::borrow::each;
use super::borrow::without_site;
use crate::mir::Binary;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk;
use crate::walk::Change;

/// The function of sharp/runtime that writes an `int` after as many of a byte as make it so long.
pub(super) const PADDED: &str = "sharp_text_int_padded";

/// The most parts of a function that is written where its text goes.
const MOST_PARTS: usize = 48;

/// How many functions deep the text is written.
const ROUNDS: usize = 3;

pub(super) fn with_written(mut program: Program) -> Program {
    let pads: Vec<bool> =
        program.functions.iter().map(|function| function.name.ends_with(b"StringMembers::padStart")).collect();
    for round in 0..ROUNDS {
        let small: Vec<Option<Small>> = program.functions.iter().map(Small::of).collect();
        if round > 0 && small.iter().all(Option::is_none) {
            break;
        }
        for function in &mut program.functions {
            let mut body = std::mem::take(&mut function.body);
            walk::statements(&mut body, &mut Joined { small: &small, pads: &pads, locals: &mut function.locals });
            function.body = body;
        }
    }

    program
}

/// A function that only writes a text from what it is given.
struct Small {
    value: Expression,
    parameters: Vec<Type>,
}

impl Small {
    fn of(function: &Function) -> Option<Self> {
        let [Statement::Return(Some(value))] = function.body.as_slice() else {
            return None;
        };
        if function.asynchronous || function.yields.is_some() || function.returns != Some(Type::Text) {
            return None;
        }
        let kinds = &function.locals[..function.parameters];
        let mut count = 0;
        each(value, &mut |_| count += 1);
        if count > MOST_PARTS || !is_text(value, kinds) {
            return None;
        }

        Some(Self { value: value.clone(), parameters: kinds.to_vec() })
    }
}

/// Whether the expression writes a text from the parameters, runs no other code, and throws nothing.
fn is_text(value: &Expression, kinds: &[Type]) -> bool {
    match without_site(value) {
        Expression::Text(_) => true,
        Expression::Local(local) => kinds.get(local.0) == Some(&Type::Text),
        Expression::Join(parts) => parts.iter().all(|part| is_text(part, kinds)),
        Expression::IntToText(value) => is_number(value, kinds),
        Expression::Runtime(PADDED, _, given) => given.iter().all(|given| is_number(given, kinds)),
        Expression::Conditional(condition, then, otherwise) => {
            is_number(condition, kinds) && is_text(then, kinds) && is_text(otherwise, kinds)
        }
        _ => false,
    }
}

/// As [`is_text`], of an `int` or a `bool`.
fn is_number(value: &Expression, kinds: &[Type]) -> bool {
    match without_site(value) {
        Expression::Int(_) | Expression::Bool(_) => true,
        Expression::Local(local) => matches!(kinds.get(local.0), Some(Type::Int | Type::Bool)),
        Expression::Binary(Binary::Divide | Binary::Remainder, Type::Int, one, other) => {
            matches!(without_site(other), Expression::Int(by) if *by > 0) && is_number(one, kinds)
        }
        Expression::Binary(
            Binary::Equal
            | Binary::NotEqual
            | Binary::Less
            | Binary::LessOrEqual
            | Binary::Greater
            | Binary::GreaterOrEqual,
            Type::Int | Type::Bool,
            one,
            other,
        )
        | Expression::And(one, other)
        | Expression::Or(one, other) => is_number(one, kinds) && is_number(other, kinds),
        _ => false,
    }
}

/// Writes each text where it goes.
struct Joined<'program> {
    small: &'program [Option<Small>],
    pads: &'program [bool],
    locals: &'program mut Vec<Type>,
}

impl Change for Joined<'_> {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        if let Some(padded) = self.padded(found) {
            *found = padded;

            return false;
        }
        if let Expression::Join(parts) = found {
            for part in parts {
                if let Expression::Call(called, given) = without_site(part)
                    && let Some(small) = &self.small[called.0]
                    && let Some(written) = self.written(small, given)
                {
                    *part = written;
                }
            }
        }

        false
    }
}

impl Joined<'_> {
    /// The `int` that the expression writes at the end of a text of one byte as often as it takes.
    fn padded(&self, found: &Expression) -> Option<Expression> {
        let Expression::Call(called, given) = found else {
            return None;
        };
        let [text, length, padding] = given.as_slice() else {
            return None;
        };
        let value = match without_site(text) {
            Expression::IntToText(value) => value,
            Expression::Join(parts) => match parts.as_slice() {
                [part] if let Expression::IntToText(value) = without_site(part) => value,
                _ => return None,
            },
            _ => return None,
        };
        let Expression::Text(padding) = without_site(padding) else {
            return None;
        };
        let [padding @ 0..0x80] = padding[..] else {
            return None;
        };
        let given = vec![value.as_ref().clone(), length.clone(), Expression::Int(padding.into())];

        self.pads[called.0].then_some(Expression::Runtime(PADDED, Type::Text, given))
    }

    /// The text of the function for what it is given, each worked out once and in its order.
    fn written(&mut self, small: &Small, given: &[Expression]) -> Option<Expression> {
        let is_simple = |given: &Expression| {
            matches!(
                without_site(given),
                Expression::Local(_) | Expression::Int(_) | Expression::Bool(_) | Expression::Text(_)
            )
        };
        let are_simple = given.iter().all(is_simple);
        let is_held = |kind: Type| matches!(kind, Type::Int | Type::Bool);
        if given.len() != small.parameters.len() || !are_simple && !small.parameters.iter().all(|kind| is_held(*kind)) {
            return None;
        }
        let mut sets = Vec::new();
        let mut parts = Vec::with_capacity(given.len());
        for (given, kind) in given.iter().zip(&small.parameters) {
            if are_simple || matches!(without_site(given), Expression::Int(_) | Expression::Bool(_)) {
                parts.push(given.clone());
            } else {
                self.locals.push(*kind);
                let held = Local(self.locals.len() - 1);
                sets.push(Expression::Assign(held, Box::new(given.clone())));
                parts.push(Expression::Local(held));
            }
        }
        let mut value = small.value.clone();
        walk::expression(&mut value, &mut Given(&parts));
        if !sets.is_empty() {
            let first = first_number(&mut value)?;
            let read = std::mem::replace(first, Expression::Bool(false));
            *first = sets.into_iter().rev().fold(read, |read, set| Expression::Then(Box::new(set), Box::new(read)));
        }

        Some(value)
    }
}

/// The first number that the text is written from, which is worked out before any other part of it.
fn first_number(value: &mut Expression) -> Option<&mut Expression> {
    match value {
        Expression::At(_, value) => first_number(value),
        Expression::Join(parts) => {
            parts.iter_mut().find(|part| !matches!(without_site(part), Expression::Text(_))).and_then(first_number)
        }
        Expression::IntToText(value) => Some(value),
        Expression::Runtime(_, _, given) => given.first_mut(),
        Expression::Conditional(condition, ..) => Some(condition),
        _ => None,
    }
}

/// Puts what the function is given in place of its parameters.
struct Given<'given>(&'given [Expression]);

impl Change for Given<'_> {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        let Expression::Local(local) = found else {
            return false;
        };
        *found = self.0[local.0].clone();

        true
    }
}
