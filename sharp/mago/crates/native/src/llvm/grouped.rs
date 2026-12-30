//! Adds to a `List` a `Map` holds where it lies.
//!
//! Code takes the list out, adds to it and puts it back, as a `List` is a value: `let found = groups[key] ?? [];
//! found.add(value); groups[key] = found;`. While the code holds it the `Map` does too, so the add would copy the whole
//! list. Where nothing else names the list between, the add is one step of the `Map`, as it is in `groupBy`.
//!
//! A value that code changes in any other way between, such as the `Map` a `Map` holds, is taken out of its place while
//! it is worked on, so its change copies nothing either.

use super::borrow::Node;
use super::borrow::each_in;
use super::borrow::each_written;
use super::borrow::is_quiet;
use super::borrow::reads;
use super::borrow::without_site;
use super::borrow::writes;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk;
use crate::walk::Change;

pub(super) fn with_grouped(mut program: Program) -> Program {
    for function in &mut program.functions {
        let mut puts = false;
        each_in(&function.body, &mut |node| {
            puts |= matches!(node, Node::Expression(Expression::Put(..)));
        });
        if puts {
            let mut names = Names(vec![0; function.locals.len()]);
            walk::statements(&mut function.body, &mut names);
            in_statements(&mut function.body, &names.0);
            if !catches(&function.body) {
                take_out(&mut function.body, &names.0);
            }
        }
    }

    program
}

/// How many places name each local.
struct Names(Vec<usize>);

impl Change for Names {
    fn local(&mut self, local: &mut Local) {
        self.0[local.0] += 1;
    }
}

fn in_statements(statements: &mut Vec<Statement>, names: &[usize]) {
    let mut at = 0;
    while at < statements.len() {
        if let Some((count, adds)) = grouped(&statements[at..], names) {
            let added = adds.len();
            statements.splice(at..at + count, adds);
            at += added;
            continue;
        }
        match &mut statements[at] {
            Statement::If { then, otherwise, .. } => {
                in_statements(then, names);
                in_statements(otherwise, names);
            }
            Statement::Loop { body, .. } => in_statements(body, names),
            Statement::Try { body, catches, finally } => {
                in_statements(body, names);
                for catch in catches {
                    in_statements(&mut catch.body, names);
                }
                in_statements(finally, names);
            }
            _ => {}
        }
        at += 1;
    }
}

/// How many of the statements take a list out of a `Map`, add to it and put it back, and what adds to it there.
fn grouped(statements: &[Statement], names: &[usize]) -> Option<(usize, Vec<Statement>)> {
    let Statement::Set(held, taken) = statements.first()? else {
        return None;
    };
    let Expression::Conditional(missing, none, found) = without_site(taken) else {
        return None;
    };
    let (Expression::IsNull(looked), Expression::List(element, empty)) = (without_site(missing), without_site(none))
    else {
        return None;
    };
    let Expression::Assign(kept, lookup) = without_site(looked) else {
        return None;
    };
    let Expression::Lookup(table, key, kind, Type::List(of)) = without_site(lookup) else {
        return None;
    };
    let key = without_site(key);
    let symbol = match (kind, element) {
        (Type::Text, Element::Word) => "sharp_table_group_text_word",
        (Type::Text, Element::Byte) => "sharp_table_group_text_byte",
        (Type::Text, Element::Counted) => "sharp_table_group_text_reference",
        (Type::Int, Element::Word) => "sharp_table_group_word_word",
        (Type::Int, Element::Byte) => "sharp_table_group_word_byte",
        (Type::Int, Element::Counted) => "sharp_table_group_word_reference",
        _ => return None,
    };
    let plain = empty.is_empty()
        && element == of
        && without_site(found) == &Expression::Local(*kept)
        && names[kept.0] == 2
        && matches!(key, Expression::Local(_) | Expression::Text(_) | Expression::Int(_));
    if !plain {
        return None;
    }
    let values: Vec<&Expression> = statements
        .get(1..)?
        .iter()
        .map_while(|statement| match statement {
            Statement::Append(Place::Local(local), value) if local == held => Some(value),
            _ => None,
        })
        .collect();
    let Statement::Evaluate(put) = statements.get(values.len() + 1)? else {
        return None;
    };
    let Expression::Put(place, at, Some(value), _) = without_site(put) else {
        return None;
    };
    let same = !values.is_empty()
        && reads(table, place)
        && without_site(at) == key
        && without_site(value) == &Expression::Local(*held)
        && names[held.0] == values.len() + 2;
    let stays = |value: &Expression| {
        let own = matches!(place.as_ref(), Place::Local(table) if !named(value, *table));

        (own || is_quiet(value)) && !matches!(key, Expression::Local(local) if writes(value, *local))
    };
    // What a later one works out would find what an earlier one added.
    if !same || !values.iter().take(1).all(|value| stays(value)) || !values.iter().skip(1).all(|value| is_quiet(value))
    {
        return None;
    }
    let adds = values.iter().map(|&value| {
        Statement::Evaluate(Expression::Mutate(symbol, place.clone(), vec![key.clone(), value.clone()], None))
    });

    Some((values.len() + 2, adds.collect()))
}

/// Whether the function goes on after a throw, and could then read a `Map` whose value is taken out.
fn catches(statements: &[Statement]) -> bool {
    let mut found = false;
    each_in(statements, &mut |node| found |= matches!(node, Node::Statement(Statement::Try { .. })));

    found
}

/// Takes each value out of its `Map` that the statements read, work on and put back.
fn take_out(statements: &mut Vec<Statement>, names: &[usize]) {
    let mut at = 0;
    while at < statements.len() {
        if let Some(taken) = taken_out(&statements[at..], names) {
            statements.splice(at..=at, taken);
            at += 2;
            continue;
        }
        match &mut statements[at] {
            Statement::If { then, otherwise, .. } => {
                take_out(then, names);
                take_out(otherwise, names);
            }
            Statement::Loop { body, .. } | Statement::ForEach { body, .. } => take_out(body, names),
            _ => {}
        }
        at += 1;
    }
}

/// What reads the value in place of the first statement, where one of the next puts it back and none between names the
/// `Map`.
fn taken_out(statements: &[Statement], names: &[usize]) -> Option<[Statement; 2]> {
    let Statement::Set(held, read) = statements.first()? else {
        return None;
    };
    let Expression::Conditional(missing, none, found) = without_site(read) else {
        return None;
    };
    let Expression::IsNull(looked) = without_site(missing) else {
        return None;
    };
    let Expression::Assign(kept, lookup) = without_site(looked) else {
        return None;
    };
    let Expression::Lookup(table, key, kind, of @ (Type::List(_) | Type::Table { .. })) = without_site(lookup) else {
        return None;
    };
    let (Expression::Local(table), key) = (without_site(table), without_site(key)) else {
        return None;
    };
    let symbol = match kind {
        Type::Text => "sharp_table_take_text",
        Type::Int => "sharp_table_take_word",
        _ => return None,
    };
    let empty = match without_site(none) {
        Expression::List(_, items) => items.is_empty(),
        Expression::Table { entries, .. } => entries.is_empty(),
        _ => false,
    };
    let plain = empty
        && held != table
        && without_site(found) == &Expression::Local(*kept)
        && names[kept.0] == 2
        && matches!(key, Expression::Local(_) | Expression::Text(_) | Expression::Int(_));
    if !plain {
        return None;
    }
    let puts_back = |statement: &Statement| {
        let Statement::Evaluate(put) = statement else {
            return false;
        };

        matches!(without_site(put), Expression::Put(place, at, Some(value), _)
            if matches!(place.as_ref(), Place::Local(local) if local == table)
                && without_site(at) == key
                && without_site(value) == &Expression::Local(*held))
    };
    let next = &statements[1..];
    let between = &next[..next.iter().position(puts_back)?];
    let written = |local: Local| {
        let mut found = false;
        each_in(between, &mut |node| each_written(node, &mut |written| found |= written == local));

        found
    };
    let mut leaves = false;
    each_in(between, &mut |node| {
        leaves |= matches!(
            node,
            Node::Statement(
                Statement::Return(_)
                    | Statement::Break(_)
                    | Statement::Continue(_)
                    | Statement::Goto(_)
                    | Statement::Label(_)
                    | Statement::Yield(_)
            )
        );
    });
    let mut names = Names(vec![0; names.len()]);
    walk::statements(&mut between.to_vec(), &mut names);
    if leaves || between.is_empty() || names.0[table.0] > 0 || matches!(key, Expression::Local(key) if written(*key)) {
        return None;
    }
    let taken = Expression::Mutate(symbol, Box::new(Place::Local(*table)), vec![key.clone()], Some(*of));
    let missing = Expression::IsNull(Box::new(Expression::Local(*held)));

    Some([
        Statement::Set(*held, taken),
        Statement::If {
            condition: missing,
            then: vec![Statement::Set(*held, none.as_ref().clone())],
            otherwise: Vec::new(),
        },
    ])
}

/// Whether the expression names the local.
fn named(expression: &Expression, local: Local) -> bool {
    let mut names = Names(vec![0; local.0 + 1]);
    let mut expression = expression.clone();
    walk::expression(&mut expression, &mut Within(&mut names, local));

    names.0[local.0] > 0
}

/// Counts the places that name one local alone.
struct Within<'names>(&'names mut Names, Local);

impl Change for Within<'_> {
    fn local(&mut self, local: &mut Local) {
        if *local == self.1 {
            self.0.local(local);
        }
    }
}
