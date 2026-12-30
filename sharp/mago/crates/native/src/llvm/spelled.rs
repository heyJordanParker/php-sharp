//! Writes the characters of a `string` in another order in one step.
//!
//! `word.characters().reversed().join("")` and `word.characters().sortedBy(letter => letter).join("")` make a list of
//! `string`s, another one in the new order, and then the text of it. No other code sees either list, so the text is
//! written from the first one alone.

use super::borrow::without_site;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::walk;
use crate::walk::Change;

pub(super) fn with_spelled(mut program: Program) -> Program {
    let cuts: Vec<bool> = program.functions.iter().map(is_cut).collect();
    let joins: Vec<bool> = program.functions.iter().map(super::joined::is_join).collect();
    if !cuts.contains(&true) || !joins.contains(&true) {
        return program;
    }
    for function in &mut program.functions {
        walk::statements(&mut function.body, &mut Spelled { cuts: &cuts, joins: &joins });
    }

    program
}

/// Whether the function does nothing but give the characters of its argument.
fn is_cut(function: &Function) -> bool {
    let [Statement::Return(Some(value))] = function.body.as_slice() else {
        return false;
    };

    matches!(without_site(value), Expression::Runtime("sharp_mb_str_split", _, given)
        if matches!(given.as_slice(), [text, length, encoding]
            if *without_site(text) == Expression::Local(Local(0))
                && *without_site(length) == Expression::Int(1)
                && *without_site(encoding) == Expression::Text(b"UTF-8".to_vec())))
}

struct Spelled<'program> {
    cuts: &'program [bool],
    joins: &'program [bool],
}

impl Spelled<'_> {
    /// The function that writes the characters in the order the list has, and what it takes.
    fn spelled(&self, value: &Expression) -> Option<(&'static str, Vec<Expression>)> {
        let Expression::Call(called, given) = value else {
            return None;
        };
        let ([list, separator], true) = (given.as_slice(), self.joins[called.0]) else {
            return None;
        };
        if *without_site(separator) != Expression::Text(Vec::new()) {
            return None;
        }
        let Expression::Runtime(order, _, given) = without_site(list) else {
            return None;
        };
        let (symbol, characters, more) = match (*order, given.as_slice()) {
            ("sharp_list_reversed_references", [characters]) => ("sharp_text_reversed", characters, None),
            ("sharp_list_sorted_texts", [characters, descending]) => {
                ("sharp_text_sorted", characters, Some(descending.clone()))
            }
            _ => return None,
        };
        let Expression::Call(cut, text) = without_site(characters) else {
            return None;
        };

        self.cuts[cut.0].then(|| (symbol, text.iter().cloned().chain(more).collect()))
    }
}

impl Change for Spelled<'_> {
    fn replaces(&mut self, value: &mut Expression) -> bool {
        if let Some((symbol, given)) = self.spelled(value) {
            *value = Expression::Runtime(symbol, crate::mir::Type::Text, given);
        }

        false
    }
}
