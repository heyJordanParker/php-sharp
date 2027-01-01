//! Makes a new `List` with the room a loop fills.
//!
//! A loop that counts to a bound and adds to the list in every turn, as `for (let x = 0; x < size; x++) { row.add(0); }`,
//! says how many elements the list gets. Made with room for them, it never grows, and has no room it doesn't use. The
//! room is a guess that nothing rests on: a list grows past it, and room without elements stays unwritten. A list that
//! only some turns add to has room where the loop is a short one.

use super::borrow::Node;
use super::borrow::each;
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
    let long = fills(condition);
    let (Counted { from, to, ends }, counts) = match (counted(condition, step, tries), long) {
        (Some(counted), _) => (counted, true),
        (None, Some((_, to))) => (Counted { from: &Expression::Int(0), to, ends: false }, false),
        _ => return at,
    };
    // How many turns add an element is then not known, as where a condition says which do.
    let all = counts && !leaves(body);
    let mut filled: Vec<(Local, i64)> = Vec::new();
    for statement in body {
        if let Statement::Append(Place::Local(list), _) = statement {
            match filled.iter_mut().find(|(known, _)| known == list) {
                Some((_, times)) => *times += i64::from(all),
                None => filled.push((*list, i64::from(all))),
            }
        }
    }
    let mut perhaps = Vec::new();
    for statement in body {
        if let Statement::If { then, otherwise, .. } = statement {
            super::loops::once_in(then, &mut perhaps);
            super::loops::once_in(otherwise, &mut perhaps);
        }
    }
    for list in perhaps {
        if !filled.iter().any(|(known, _)| *known == list) {
            filled.push((list, 0));
        }
    }
    // A loop that goes on for as long as the list is a short one gives it that many.
    if !counts {
        filled.retain(|(list, _)| long.is_some_and(|(long, _)| *list == long));
        for (_, times) in &mut filled {
            *times = 1;
        }
    }
    let mut moved: Vec<(usize, Vec<Statement>)> = Vec::new();
    for (list, times) in filled {
        let made = statements[..at].iter().rposition(|statement| !passes(statement, list, tries));
        let Some(made) = made else {
            continue;
        };
        if let Statement::Set(held, value) = &statements[made]
            && *held == list
            && let Expression::List(element, first) = without_site(value)
            && (first.is_empty() || (!tries && stay(first, &statements[made + 1..at])))
        {
            let symbol = match element {
                Element::Word if times == 0 => "sharp_list_some_words",
                Element::Byte if times == 0 => "sharp_list_some_bytes",
                Element::Counted if times == 0 => "sharp_list_some_references",
                _ if times == 0 => "sharp_list_some_mixed",
                Element::Word => "sharp_list_counted_words",
                Element::Byte => "sharp_list_counted_bytes",
                Element::Counted => "sharp_list_counted_references",
                _ => "sharp_list_counted_mixed",
            };
            // What the source adds right after the loop, or to begin with, needs room as well.
            let after = statements[at + 1..].iter().map_while(|statement| match statement {
                Statement::Append(Place::Local(held), _) => Some(usize::from(*held == list)),
                Statement::Line(_) => Some(0),
                _ => None,
            });
            let more = i64::try_from(first.len() + after.sum::<usize>()).unwrap_or(0);
            let more = if ends { more + times.max(1) } else { more };
            let mut given = vec![to.clone(), from.clone(), Expression::Int(times), Expression::Int(more)];
            if times == 0 {
                given.remove(2);
            }
            let mut set = vec![Statement::Set(list, Expression::Runtime(symbol, Type::List(*element), given))];
            set.extend(first.iter().map(|value| Statement::Append(Place::Local(list), value.clone())));
            moved.push((made, set));
        }
    }
    moved.sort_unstable_by_key(|(made, _)| *made);
    let mut place = at;
    for (made, _) in moved.iter().rev() {
        statements.remove(*made);
        place -= 1;
    }
    let count = moved.iter().map(|(_, set)| set.len()).sum::<usize>();
    statements.splice(place..place, moved.into_iter().flat_map(|(_, set)| set));

    place + count
}

/// Whether the values are the same once the statements ran, which only set locals.
fn stay(values: &[Expression], between: &[Statement]) -> bool {
    let is_read = |value: &Expression| {
        let mut reads = true;
        each(value, &mut |node| {
            reads &= !matches!(node, Node::Expression(expression) if !matches!(
                expression,
                Expression::Int(_)
                    | Expression::Float(_)
                    | Expression::Bool(_)
                    | Expression::Text(_)
                    | Expression::Local(_)
                    | Expression::At(..)
                    | Expression::Index(..)
            ));
        });

        reads
    };
    let keeps = |statement: &Statement| match statement {
        Statement::Line(_) => true,
        Statement::Set(local, value) => is_quiet(value) && !values.iter().any(|read| names(read, *local)),
        _ => false,
    };

    values.iter().all(is_read) && between.iter().all(keeps)
}

/// Whether the expression reads the local.
fn names(expression: &Expression, local: Local) -> bool {
    let mut named = false;
    each(expression, &mut |node| {
        named |= matches!(node, Node::Expression(Expression::Local(read)) if *read == local);
    });

    named
}

/// The list that the loop fills until it has as many elements as the condition says, and how many that is.
fn fills(condition: &Expression) -> Option<(Local, &Expression)> {
    match without_site(condition) {
        Expression::And(one, two) => fills(one).or_else(|| fills(two)),
        Expression::Binary(Binary::Less, Type::Int, count, to) if is_quiet(to) => match without_site(count) {
            Expression::Count(list) => match without_site(list) {
                Expression::Local(list) => Some((*list, &**to)),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

/// A loop that counts a local by one, with one turn for each number from one to the other.
struct Counted<'loops> {
    from: &'loops Expression,
    to: &'loops Expression,
    /// Whether there is a turn for the last number too.
    ends: bool,
}

fn counted<'loops>(condition: &'loops Expression, step: &[Statement], tries: bool) -> Option<Counted<'loops>> {
    let Expression::Binary(operator, Type::Int, counter, bound) = without_site(condition) else {
        return None;
    };
    let (goes, ends) = match operator {
        Binary::Less => (Binary::Add, false),
        Binary::LessOrEqual => (Binary::Add, true),
        Binary::Greater => (Binary::Subtract, false),
        Binary::GreaterOrEqual => (Binary::Subtract, true),
        _ => return None,
    };
    let Expression::Local(local) = without_site(counter) else {
        return None;
    };
    let [Statement::Evaluate(step)] = step else {
        return None;
    };
    let Expression::Assign(changed, value) = without_site(step) else {
        return None;
    };
    let Expression::Binary(way, Type::Int, start, by) = without_site(value) else {
        return None;
    };
    let ones = without_site(start) == &Expression::Local(*local) && without_site(by) == &Expression::Int(1);
    let (from, to) = if goes == Binary::Add { (counter, bound) } else { (bound, counter) };

    (changed == local && *way == goes && ones && (is_quiet(bound) || (!tries && is_number(bound)))).then_some(Counted {
        from,
        to,
        ends,
    })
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
