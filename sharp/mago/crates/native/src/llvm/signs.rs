//! Passes a character to a function as its number.
//!
//! `Commands.valueOf(letter)` in a loop over a text's characters made the `string` of each one for a function that asks
//! which character it is. The function is written again with the number in place of that `string`, as Rust passes a
//! `char`, and each call that has the number calls that one.

use std::collections::BTreeMap;

use super::letters;
use super::letters::Known;
use super::letters::Takes;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Type;
use crate::walk;
use crate::walk::Change;

/// Has each call pass the characters that `takes` says as numbers, to copies of the functions as `sources` holds them.
pub(super) fn with_signs(
    functions: &mut Vec<Function>,
    sources: &BTreeMap<usize, Function>,
    known: &Known,
    takes: &Takes,
) {
    let mut passed = Passed { takes, made: BTreeMap::new(), next: functions.len(), waiting: Vec::new() };
    for function in functions.iter_mut() {
        walk::statements(&mut function.body, &mut passed);
    }
    let mut at = 0;
    while at < passed.waiting.len() {
        let (of, places) = passed.waiting[at].clone();
        let mut function = sources[&of].clone();
        for place in &places {
            function.locals[*place] = Type::Int;
        }
        letters::read_numbers(&mut function, &places, known, takes);
        walk::statements(&mut function.body, &mut passed);
        functions.push(function);
        at += 1;
    }
}

struct Passed<'program> {
    takes: &'program Takes,
    /// The copies, by the function and the places of the characters it takes as numbers.
    made: BTreeMap<(usize, Vec<usize>), FunctionId>,
    next: usize,
    waiting: Vec<(usize, Vec<usize>)>,
}

impl Change for Passed<'_> {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        let Expression::Call(called, given) = found else {
            return false;
        };
        let takes = |place: &usize| self.takes.has(called.0, Local(*place));
        let places: Vec<usize> =
            (0..given.len()).filter(takes).filter(|place| letters::part(&given[*place]).is_some()).collect();
        if places.is_empty() {
            return false;
        }
        for place in &places {
            if let Some(number) = letters::part(&given[*place]).cloned() {
                given[*place] = number;
            }
        }
        let key = (called.0, places);
        *called = *self.made.entry(key.clone()).or_insert_with(|| {
            self.waiting.push(key);
            self.next += 1;

            FunctionId(self.next - 1)
        });
        for value in given {
            walk::expression(value, self);
        }

        true
    }
}
