//! Puts the values of a `List` in another order without a holder more for each.
//!
//! `orders.filter(isOpen).sortedBy(order => order.price)` sorts a list that no other code reads: once its values stand in
//! the new list, it goes. So the new list takes its holders over, where it would else give each value one more, and the
//! old list would take one away right after.

use std::collections::BTreeMap;

use super::borrow::without_site;
use crate::mir::Expression;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::walk;
use crate::walk::Change;

pub(super) fn with_last(mut program: Program) -> Program {
    let mut found = Found { sorts: BTreeMap::new() };
    let count = program.functions.len();
    for id in 0..count {
        let Some(symbol) = sorted(&program.functions[id].body) else {
            continue;
        };
        let mut last = program.functions[id].clone();
        if let Some(Statement::Return(Some(value))) = last.body.last_mut()
            && let Expression::Runtime(name, ..) = inner(value)
        {
            *name = symbol;
        }
        program.functions.push(last);
        found.sorts.insert(id, program.functions.len() - 1);
    }
    for function in &mut program.functions {
        walk::statements(&mut function.body, &mut found);
    }

    program
}

/// The function that takes over the values of the list a function ends with sorting, its first argument.
fn sorted(body: &[Statement]) -> Option<&'static str> {
    let Some(Statement::Return(Some(value))) = body.last() else {
        return None;
    };
    let Expression::Runtime(symbol, _, given) = without_site(value) else {
        return None;
    };

    given.first().filter(|list| *without_site(list) == Expression::Local(Local(0))).and_then(|_| last_of(symbol))
}

/// The function of sharp/runtime that does what `symbol`'s does with a list no code reads after it.
fn last_of(symbol: &str) -> Option<&'static str> {
    Some(match symbol {
        "sharp_list_reversed_references" => "sharp_list_reversed_last_references",
        "sharp_list_sorted_references_by_ints" => "sharp_list_sorted_last_references_by_ints",
        "sharp_list_sorted_references_by_floats" => "sharp_list_sorted_last_references_by_floats",
        "sharp_list_sorted_references_by_texts" => "sharp_list_sorted_last_references_by_texts",
        "sharp_list_sorted_references_by_nullables" => "sharp_list_sorted_last_references_by_nullables",
        "sharp_list_sorted_mixed_by_ints" => "sharp_list_sorted_last_mixed_by_ints",
        "sharp_list_sorted_mixed_by_floats" => "sharp_list_sorted_last_mixed_by_floats",
        "sharp_list_sorted_mixed_by_texts" => "sharp_list_sorted_last_mixed_by_texts",
        "sharp_list_sorted_mixed_by_nullables" => "sharp_list_sorted_last_mixed_by_nullables",
        _ => return None,
    })
}

fn inner(value: &mut Expression) -> &mut Expression {
    match value {
        Expression::At(_, held) => inner(held),
        value => value,
    }
}

/// Whether what the expression gives is held by nothing the code names, unless a holder of its own says so.
fn is_made(value: &Expression) -> bool {
    matches!(without_site(value), Expression::Call(..) | Expression::Runtime(..) | Expression::List(..))
}

struct Found {
    /// Each function that ends with sorting its first argument, and the one that takes its values over.
    sorts: BTreeMap<usize, usize>,
}

impl Change for Found {
    fn replaces(&mut self, value: &mut Expression) -> bool {
        match value {
            Expression::Call(called, given) if given.first().is_some_and(is_made) => {
                if let Some(&last) = self.sorts.get(&called.0) {
                    *called = FunctionId(last);
                }
            }
            Expression::Runtime(symbol, _, given) if given.first().is_some_and(is_made) => {
                if let Some(last) = last_of(symbol) {
                    *symbol = last;
                }
            }
            _ => {}
        }

        false
    }
}
