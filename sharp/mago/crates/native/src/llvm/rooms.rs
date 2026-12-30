//! Makes a new `List` with the room a loop fills.
//!
//! A loop that counts to a bound and adds to the list in every turn, as `for (let x = 0; x < size; x++) { row.add(0); }`,
//! says how many elements the list gets. Made with room for them, it never grows, and has no room it doesn't use. The
//! room is a guess that nothing rests on: a list grows past it, and room without elements stays unwritten.

use super::borrow::Node;
use super::borrow::each_in;
use super::borrow::is_quiet;
use super::borrow::without_site;
use crate::mir::Binary;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;

pub(super) fn with_rooms(mut program: Program) -> Program {
    for function in &mut program.functions {
        let mut tries = false;
        each_in(&function.body, &mut |node| tries |= matches!(node, Node::Statement(Statement::Try { .. })));
        in_statements(&mut function.body, tries);
    }

    program
}

fn in_statements(statements: &mut Vec<Statement>, tries: bool) {
    let mut at = 0;
    while at < statements.len() {
        if let Statement::Loop { .. } = &statements[at] {
            at = before_loop(statements, at, tries);
        }
        match &mut statements[at] {
            Statement::If { then, otherwise, .. } => {
                in_statements(then, tries);
                in_statements(otherwise, tries);
            }
            Statement::Loop { body, .. } => in_statements(body, tries),
            Statement::Try { body, catches, finally } => {
                in_statements(body, tries);
                for catch in catches {
                    in_statements(&mut catch.body, tries);
                }
                in_statements(finally, tries);
            }
            _ => {}
        }
        at += 1;
    }
}

/// Moves each new list the loop fills to right before it, where its room is known. Gives the loop's place, which the
/// moves leave as it is.
fn before_loop(statements: &mut Vec<Statement>, at: usize, tries: bool) -> usize {
    let Statement::Loop { condition, body, step, test_first: true } = &statements[at] else {
        return at;
    };
    let Some((counter, bound)) = counted(condition, step, tries) else {
        return at;
    };
    if leaves(body) {
        return at;
    }
    let mut filled: Vec<(Local, i64)> = Vec::new();
    for statement in body {
        if let Statement::Append(Place::Local(list), _) = statement {
            match filled.iter_mut().find(|(known, _)| known == list) {
                Some((_, times)) => *times += 1,
                None => filled.push((*list, 1)),
            }
        }
    }
    let mut moved = Vec::new();
    for (list, times) in filled {
        let made = statements[..at].iter().rposition(|statement| !passes(statement, list, tries));
        if let Some(made) = made
            && let Statement::Set(held, value) = &statements[made]
            && *held == list
            && let Expression::List(element, empty) = without_site(value)
            && empty.is_empty()
        {
            let symbol = match element {
                Element::Word => "sharp_list_counted_words",
                Element::Byte => "sharp_list_counted_bytes",
                Element::Counted => "sharp_list_counted_references",
                Element::Mixed => "sharp_list_counted_mixed",
            };
            let given = vec![bound.clone(), Expression::Local(counter), Expression::Int(times)];
            moved.push((made, Statement::Set(list, Expression::Runtime(symbol, Type::List(*element), given))));
        }
    }
    moved.sort_unstable_by_key(|(made, _)| *made);
    let mut place = at;
    for (made, _) in moved.iter().rev() {
        statements.remove(*made);
        place -= 1;
    }
    let count = moved.len();
    statements.splice(place..place, moved.into_iter().map(|(_, set)| set));

    place + count
}

/// The local a loop counts up by one, and the bound it stays below.
fn counted<'loops>(
    condition: &'loops Expression,
    step: &[Statement],
    tries: bool,
) -> Option<(Local, &'loops Expression)> {
    let Expression::Binary(Binary::Less, Type::Int, counter, bound) = without_site(condition) else {
        return None;
    };
    let Expression::Local(counter) = without_site(counter) else {
        return None;
    };
    let [Statement::Evaluate(step)] = step else {
        return None;
    };
    let Expression::Assign(changed, value) = without_site(step) else {
        return None;
    };
    let Expression::Binary(Binary::Add, Type::Int, from, by) = without_site(value) else {
        return None;
    };
    let ones = without_site(from) == &Expression::Local(*counter) && without_site(by) == &Expression::Int(1);

    (changed == counter && ones && (is_quiet(bound) || (!tries && is_number(bound)))).then_some((*counter, bound))
}

/// Whether working the expression out does nothing but to count, which may throw.
fn is_number(expression: &Expression) -> bool {
    match without_site(expression) {
        Expression::Binary(_, Type::Int, one, two) => is_number(one) && is_number(two),
        expression => is_quiet(expression),
    }
}

/// Whether a turn may end before the last statement of the body, so that it may add less.
fn leaves(body: &[Statement]) -> bool {
    body.iter().any(|statement| match statement {
        Statement::Break(_) | Statement::Continue(_) | Statement::Return(_) => true,
        Statement::If { then, otherwise, .. } => leaves(then) || leaves(otherwise),
        _ => false,
    })
}

/// Whether the list may as well be made after the statement: it names no list, and no `catch` finds the list missing.
fn passes(statement: &Statement, list: Local, tries: bool) -> bool {
    let plain = match statement {
        Statement::Line(_) => return true,
        Statement::Set(held, value) => *held != list && (!tries || is_quiet(value)),
        Statement::Evaluate(_) => !tries,
        _ => false,
    };
    let mut named = false;
    super::borrow::each_statement(statement, &mut |node| {
        named |= matches!(node, Node::Expression(Expression::Local(local)) if *local == list);
        named |= matches!(node, Node::Expression(Expression::Assign(local, _)) if *local == list);
        named |= matches!(node, Node::Expression(Expression::Mutate(..) | Expression::Put(..)));
    });

    plain && !named
}
