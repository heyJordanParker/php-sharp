//! Compares two texts where the code asks for their order, as `a.compareTo(b)` does through a function.
//!
//! Code that only reads the bytes of a text for as long as an operator runs makes no text of a part of one. So
//! `text.substring(a).compareTo(text.substring(b))` then takes no memory, as `text[a..].cmp(&text[b..])` of Rust.

use super::borrow::is_quiet;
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

pub(super) fn with_compared(mut program: Program) -> Program {
    let mut orders = Orders(program.functions.iter().map(orders).collect());
    if !orders.0.contains(&true) {
        return program;
    }
    for function in &mut program.functions {
        walk::statements(&mut function.body, &mut orders);
    }

    program
}

/// Whether the function only gives the order of the first two texts it takes.
fn orders(function: &Function) -> bool {
    let mut statements = function.body.iter().filter(|statement| !matches!(statement, Statement::Line(_)));
    let (Some(Statement::Return(Some(order))), None) = (statements.next(), statements.next()) else {
        return false;
    };

    matches!(without_site(order), Expression::Binary(Binary::Compare, Type::Text, one, two)
        if *without_site(one) == Expression::Local(Local(0)) && *without_site(two) == Expression::Local(Local(1)))
}

/// Which functions give the order of two texts.
struct Orders(Vec<bool>);

impl Change for Orders {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        if let Expression::Call(function, given) = found
            && self.0[function.0]
            && given.iter().skip(2).all(is_quiet)
            && let Some(two) = given.get(1).cloned()
        {
            *found = Expression::Binary(Binary::Compare, Type::Text, Box::new(given.swap_remove(0)), Box::new(two));
        }

        false
    }
}
