//! Adds to a `List` where it is, where the code gives its place a longer one that starts with it.
//!
//! `list = [...list, item]` makes a list of all the elements for each one it adds. Nothing else reads the shorter list
//! between, so this adds the item to the list itself, as `list.add(item)` does. The place is a local, a field, or an
//! entry of a `Map` that is read as `map[key] ?? []`. A local that a function returns with more behind it is the last to
//! read its list too.

use std::ops::Range;

use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::take::bare;
use crate::take::is_plain;
use crate::take::stripped;
use crate::walk::Node;
use crate::walk::blocks;
use crate::walk::each;
use crate::walk::each_in;

pub(crate) fn extend(program: &mut Program) {
    for function in &mut program.functions {
        let own = function.parameters..function.locals.len();
        let mut uses = vec![0; own.end];
        each_in(&function.body, &mut |node| {
            if let Node::Expression(Expression::Local(local) | Expression::Assign(local, _)) = node {
                uses[local.0] += 1;
            }
            let mut place = node.changes();
            while let Some(changed) = place {
                place = match changed {
                    Place::Element(outer, _) => Some(outer),
                    Place::Local(local) => {
                        uses[local.0] += 1;
                        None
                    }
                    Place::Field(..) => None,
                };
            }
        });
        let read_once: Vec<bool> = uses.iter().map(|uses| *uses == 1).collect();
        block(&mut function.body, &mut function.locals, (&own, &read_once));
    }
}

/// `own` are the locals that nothing reads once the function returns, and `read_once` says which locals one place reads.
fn block(statements: &mut Vec<Statement>, locals: &mut Vec<Type>, (own, read_once): (&Range<usize>, &[bool])) {
    let mut at = 0;
    while at < statements.len() {
        // A `finally` can read what a `return` in its `try` leaves behind.
        let inside = if matches!(statements[at], Statement::Try { .. }) { &(0..0) } else { own };
        blocks(&mut statements[at], &mut |statements| block(statements, locals, (inside, read_once)));
        if let Some((next, added)) = read_before(&statements[at..], locals, read_once) {
            let count = added.len();
            statements.splice(at..=at + next, added);
            at += count;
            continue;
        }
        let added = returned(&statements[at], own)
            .or_else(|| added(&statements[at], locals))
            .unwrap_or_else(|| vec![statements[at].clone()]);
        let count = added.len();
        statements.splice(at..=at, added);
        at += count;
    }
}

/// The same where a statement before the write reads the entry of a `Map` for it alone, as
/// `const held = map.get(key) ?? []; map[key] = [...held, item];` does, and how many statements after it the write is.
fn read_before(
    statements: &[Statement],
    locals: &mut Vec<Type>,
    read_once: &[bool],
) -> Option<(usize, Vec<Statement>)> {
    let (Statement::Set(local, read), rest) = statements.split_first()? else {
        return None;
    };
    let next = rest.iter().position(|statement| !matches!(statement, Statement::Line(_)))?;
    let Statement::Evaluate(write) = &rest[next] else {
        return None;
    };
    let Expression::Put(table, key, Some(value), kind) = bare(write) else {
        return None;
    };
    let (element, first, more) = joined(value)?;
    if local_of(first) != Some(*local) || !*read_once.get(local.0)? {
        return None;
    }
    let whole = more
        .into_iter()
        .fold(read.clone(), |list, more| Expression::ListJoin(element, Box::new(list), Box::new(more.clone())));

    Some((next + 1, in_table(table, key, &whole, *kind, locals)?))
}

/// The statements that add to the list of a local in place, where the statement returns a longer one.
fn returned(statement: &Statement, own: &Range<usize>) -> Option<Vec<Statement>> {
    let Statement::Return(Some(value)) = statement else {
        return None;
    };
    let (element, first, rest) = joined(value)?;
    let local = local_of(first).filter(|local| own.contains(&local.0))?;
    let place = Place::Local(local);
    if rest.iter().any(|part| reads(part, &place)) {
        return None;
    }

    Some(vec![adds(place, element, rest), Statement::Return(Some(Expression::Local(local)))])
}

/// The statements that add to the list in place, where the statement gives its place a longer one.
fn added(statement: &Statement, locals: &mut Vec<Type>) -> Option<Vec<Statement>> {
    let (place, value) = match statement {
        Statement::Set(local, value) => (Place::Local(*local), value),
        Statement::Evaluate(write) => match bare(write) {
            Expression::Assign(local, value) => (Place::Local(*local), &**value),
            Expression::SetField(object, class, field, value) => {
                (Place::Field(Expression::Local(local_of(object)?), *class, *field), &**value)
            }
            Expression::SetElement(lists, index, value) if is_plain(index) => {
                (Place::Element(lists.clone(), Box::new(stripped(index))), &**value)
            }
            Expression::Put(table, key, Some(value), kind) => return in_table(table, key, value, *kind, locals),
            _ => return None,
        },
        _ => return None,
    };
    let (element, first, rest) = joined(value)?;

    (is_at(&place, first) && !rest.iter().any(|part| reads(part, &place))).then(|| vec![adds(place, element, rest)])
}

/// Whether the expression gives what the place holds.
fn is_at(place: &Place, value: &Expression) -> bool {
    match (place, bare(value)) {
        (Place::Local(local), Expression::Local(read)) => local == read,
        (Place::Field(object, class, field), Expression::Field(of, other, at)) => {
            local_of(object).is_some() && (local_of(object), class, field) == (local_of(of), other, at)
        }
        (Place::Element(lists, index), Expression::Index(list, at, _)) => {
            is_at(lists, list) && stripped(index) == stripped(at)
        }
        _ => false,
    }
}

/// The same for the entry of a `Map`, which a local holds while it grows.
fn in_table(
    table: &Place,
    key: &Expression,
    value: &Expression,
    kind: Type,
    locals: &mut Vec<Type>,
) -> Option<Vec<Statement>> {
    let (element, first, rest) = joined(value)?;
    let Expression::Conditional(none, empty, _) = first else {
        return None;
    };
    let Expression::IsNull(read) = bare(none) else {
        return None;
    };
    let Expression::Assign(_, read) = bare(read) else {
        return None;
    };
    let Expression::Lookup(held, asked, of, _) = bare(read) else {
        return None;
    };
    let is_entry = is_at(table, held) && *of == kind && is_plain(key) && stripped(key) == stripped(asked);
    let is_empty = matches!(bare(empty), Expression::List(_, items) if items.is_empty());
    if !is_entry || !is_empty || rest.iter().any(|part| reads(part, table)) {
        return None;
    }
    let mut added = Vec::new();
    let name = local_of(key).unwrap_or_else(|| {
        let name = new_local(locals, kind);
        added.push(Statement::Set(name, key.clone()));

        name
    });
    let list = new_local(locals, Type::List(element));
    let mut first = first.clone();
    asks(&mut first, name);
    added.extend([Statement::Set(list, first), adds(Place::Local(list), element, rest)]);
    let (name, list) = (Expression::Local(name), Expression::Local(list));
    let put = Expression::Put(Box::new(table.clone()), Box::new(name), Some(Box::new(list)), kind);
    added.push(Statement::Evaluate(put));

    Some(added)
}

fn new_local(locals: &mut Vec<Type>, kind: Type) -> Local {
    locals.push(kind);

    Local(locals.len() - 1)
}

/// Has the one lookup in the expression ask for the key the local holds.
fn asks(expression: &mut Expression, name: Local) {
    match expression {
        Expression::At(_, inner) | Expression::IsNull(inner) | Expression::Assign(_, inner) => asks(inner, name),
        Expression::Conditional(none, ..) => asks(none, name),
        Expression::Lookup(_, key, ..) => **key = Expression::Local(name),
        _ => {}
    }
}

/// The list a longer one starts with, and what follows it there.
fn joined(value: &Expression) -> Option<(Element, &Expression, Vec<&Expression>)> {
    let mut rest = Vec::new();
    let mut first = bare(value);
    let mut element = None;
    while let Expression::ListJoin(of, left, right) = first {
        element = Some(*of);
        rest.push(&**right);
        first = bare(left);
    }
    rest.reverse();

    Some((element?, first, rest))
}

fn adds(place: Place, element: Element, rest: Vec<&Expression>) -> Statement {
    if let [only] = rest.as_slice()
        && let Expression::List(_, items) = bare(only)
        && let [item] = items.as_slice()
    {
        return Statement::Append(place, item.clone());
    }
    let more = rest
        .into_iter()
        .cloned()
        .reduce(|left, right| Expression::ListJoin(element, Box::new(left), Box::new(right)))
        .unwrap_or_else(|| Expression::List(element, Vec::new()));

    Statement::Evaluate(Expression::Mutate(element.extending(), Box::new(place), vec![more], None))
}

/// Whether the expression names what the place holds, which the runtime then reads while it grows.
fn reads(expression: &Expression, place: &Place) -> bool {
    if let Place::Element(outer, index) = place {
        let mut names = Vec::new();
        each(index, &mut |node| {
            if let Node::Expression(Expression::Local(name)) = node {
                names.push(*name);
            }
        });

        return reads(expression, outer) || names.iter().any(|name| writes(expression, *name));
    }
    let mut reads = false;
    each(expression, &mut |node| {
        reads |= match (node, place) {
            (Node::Expression(Expression::Field(_, class, field)), Place::Field(_, of, at)) => {
                (class, field) == (of, at)
            }
            (Node::Expression(Expression::Local(read)), Place::Local(local)) => read == local,
            _ => false,
        };
    });
    let object = match place {
        Place::Local(local) => Some(*local),
        Place::Field(object, ..) => local_of(object),
        Place::Element(..) => None,
    };

    reads || object.is_none_or(|object| writes(expression, object))
}

fn writes(expression: &Expression, local: Local) -> bool {
    let mut writes = false;
    each(expression, &mut |node| {
        if let Node::Expression(
            Expression::Assign(to, _)
            | Expression::Replace(to, _)
            | Expression::Address(to)
            | Expression::Current(to, _),
        ) = node
        {
            writes |= *to == local;
        }
    });

    writes
}

fn local_of(expression: &Expression) -> Option<Local> {
    match bare(expression) {
        Expression::Local(local) => Some(*local),
        _ => None,
    }
}
