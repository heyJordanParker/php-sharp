//! Takes a `List`, a `Map` or a `string` out of its place where the code writes it back there, so what changes it in
//! between changes it where it is and copies nothing.
//!
//! `let held = lists[key] ?? []; held.add(item); lists[key] = held;` reads a list the map holds too, so adding to it
//! would copy it. Nothing looks at the entry before the write, so the read takes the list and leaves null.

use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk::Child;
use crate::walk::Node;
use crate::walk::children;
use crate::walk::each;
use crate::walk::each_in;
use crate::walk::parts;

/// Takes what each function of the program reads and writes back.
pub(crate) fn take(program: &mut Program) {
    let calm: Vec<bool> = program.functions.iter().map(only_writes_fields).collect();
    for function in &mut program.functions {
        let mut uses = vec![0; function.locals.len()];
        each_in(&function.body, &mut |node| {
            if let Node::Expression(Expression::Local(local) | Expression::Assign(local, _)) = node {
                uses[local.0] += 1;
            }
        });
        block(&mut function.body, &uses, &calm, false);
    }
}

/// Whether the function, as a constructor, writes fields of its object and does nothing else.
fn only_writes_fields(function: &Function) -> bool {
    let this = |object: &Expression| *bare(object) == Expression::Local(Local(0));
    let mut calm = !function.asynchronous && function.yields.is_none();
    each_in(&function.body, &mut |node| {
        calm &= match node {
            Node::Entered | Node::Left => true,
            Node::Statement(statement) => {
                matches!(statement, Statement::Line(_) | Statement::Evaluate(_) | Statement::Return(None))
            }
            Node::Expression(Expression::SetField(object, ..) | Expression::Initialize(object, ..)) => this(object),
            Node::Expression(expression) => is_calm(expression),
        };
    });

    calm
}

/// `uses` is how often each local is named, `calm` which constructors [`only_writes_fields`], and `caught` says whether a `try` of the function can take what the
/// statements throw.
fn block(statements: &mut [Statement], uses: &[usize], calm: &[bool], caught: bool) {
    for at in 0..statements.len() {
        let (before, after) = statements.split_at_mut(at + 1);
        if let Some(Statement::Set(local, value)) = before.last_mut()
            && let Some(found) = read(value, uses)
            && is_written_back(after, *local, &found, (calm, caught))
        {
            put(value, &found);
        }
        let caught = caught || matches!(&statements[at], Statement::Try { .. });
        parts(&mut statements[at], &mut |child| {
            if let Child::Statements(statements) = child {
                block(statements, uses, calm, caught);
            }
        });
    }
}

/// A read of an entry or an element, by the place that holds what it is in.
struct Read {
    place: Place,
    key: Expression,
    /// The type of the key of a table, and none for an index of a list.
    kind: Option<Type>,
    of: Type,
    /// The local that holds what was read while null is given another value.
    held: Option<Local>,
}

/// The read that gives the value, or that gives it where the place has one.
fn read(value: &Expression, uses: &[usize]) -> Option<Read> {
    let (found, held) = match bare(value) {
        Expression::Conditional(none, _, given) => {
            let Expression::IsNull(assigned) = bare(none) else {
                return None;
            };
            let Expression::Assign(held, found) = bare(assigned) else {
                return None;
            };
            if *bare(given) != Expression::Local(*held) || uses[held.0] != 2 {
                return None;
            }

            (bare(found), Some(*held))
        }
        found => (found, None),
    };
    let (list, key, kind, of) = match found {
        Expression::Lookup(table, key, kind @ (Type::Int | Type::Text), of) => (table, key, Some(*kind), *of),
        Expression::Index(list, index, of) => (list, index, None, *of),
        _ => return None,
    };
    let place = match bare(list) {
        Expression::Local(local) => Place::Local(*local),
        Expression::Field(object, class, index) => match bare(object) {
            Expression::Local(object) => Place::Field(Expression::Local(*object), *class, *index),
            _ => return None,
        },
        _ => return None,
    };
    let copies = matches!(of, Type::List(_) | Type::Table { .. } | Type::Text);

    (copies && is_plain(key)).then(|| Read { place, key: stripped(key), kind, of, held })
}

/// Whether the statements write what the local holds back to the place of the read, and nothing before that looks at
/// the place or changes what says where it is.
fn is_written_back(statements: &[Statement], local: Local, read: &Read, (calm, caught): (&[bool], bool)) -> bool {
    let (mut names, mut reads_field) = (vec![], false);
    each(&read.key, &mut |node| match node {
        Node::Expression(Expression::Local(name)) => names.push(*name),
        Node::Expression(Expression::Field(..)) => reads_field = true,
        _ => {}
    });
    if names.contains(&local) || read.place == Place::Local(local) {
        return false;
    }
    // The program's code can write a field that the key is read from, too.
    let is_own = matches!(read.place, Place::Local(_)) && !reads_field;
    for (at, statement) in statements.iter().enumerate() {
        if writes_back(statement, local, read) {
            // A throw would leave the place empty, which nobody sees where the function's own local is the place.
            return at > 0 && (is_own && !caught || !may_throw(&statements[..at], calm, is_own));
        }
        let mut stays = true;
        each_in(std::slice::from_ref(statement), &mut |node| {
            stays &= match node {
                Node::Entered | Node::Left => true,
                Node::Statement(statement) => match statement {
                    Statement::Set(set, _) => *set != local && !names.contains(set) && !is_local(&read.place, *set),
                    Statement::Append(place, _) | Statement::Clear(place, _) => !is_same_root(place, &read.place),
                    Statement::Line(_) | Statement::Evaluate(_) | Statement::If { .. } | Statement::Loop { .. } => true,
                    _ => false,
                },
                Node::Expression(expression) => match expression {
                    Expression::Local(name) => !is_local(&read.place, *name),
                    Expression::Assign(set, _) | Expression::Replace(set, _) | Expression::Address(set) => {
                        *set != local && !names.contains(set) && !is_local(&read.place, *set)
                    }
                    Expression::Field(_, class, index) | Expression::SetField(_, class, index, _) => {
                        !matches!(&read.place, Place::Field(_, of, at) if (of, at) == (class, index))
                    }
                    Expression::SetElement(place, ..)
                    | Expression::Mutate(_, place, ..)
                    | Expression::Put(place, ..)
                    | Expression::Remove(place, ..) => !is_same_root(place, &read.place),
                    Expression::Around(..) | Expression::Leave(..) => false,
                    _ => true,
                },
            };
        });
        if !stays {
            return false;
        }
    }

    false
}

fn is_local(place: &Place, local: Local) -> bool {
    *place == Place::Local(local)
}

/// Whether both places are in the same local, or in the same field of what may be the same object.
fn is_same_root(one: &Place, other: &Place) -> bool {
    match (one, other) {
        (Place::Element(outer, _), other) => is_same_root(outer, other),
        (Place::Local(one), Place::Local(other)) => one == other,
        (Place::Field(_, one, at), Place::Field(_, other, index)) => (one, at) == (other, index),
        _ => false,
    }
}

fn writes_back(statement: &Statement, local: Local, read: &Read) -> bool {
    let Statement::Evaluate(write) = statement else {
        return false;
    };
    let (place, key, value, kind) = match bare(write) {
        Expression::Put(place, key, Some(value), kind) => (place, key, value, Some(*kind)),
        Expression::SetElement(place, index, value) => (place, index, value, None),
        _ => return false,
    };
    let held = match &**place {
        Place::Field(object, class, index) => Place::Field(stripped(object), *class, *index),
        place => place.clone(),
    };

    held == read.place && kind == read.kind && stripped(key) == read.key && *bare(value) == Expression::Local(local)
}

/// Whether the statements can throw, or run code that can look at a field.
fn may_throw(statements: &[Statement], calm: &[bool], is_own: bool) -> bool {
    let mut throws = false;
    each_in(statements, &mut |node| {
        throws |= match node {
            Node::Entered | Node::Left | Node::Statement(_) => false,
            Node::Expression(Expression::New(_, constructor, _)) => !calm[constructor.0],
            Node::Expression(Expression::Initialize(object, ..)) => !matches!(bare(object), Expression::Allocate(_)),
            Node::Expression(expression) => {
                !is_calm(expression) || !is_own && matches!(expression, Expression::Call(..))
            }
        };
    });

    throws
}

/// Whether the expression itself, once its parts are worked out, throws nothing and runs none of the program's code.
fn is_calm(expression: &Expression) -> bool {
    matches!(
        expression,
        Expression::Int(_)
            | Expression::Float(_)
            | Expression::Bool(_)
            | Expression::Text(_)
            | Expression::Join(_)
            | Expression::IntToText(_)
            | Expression::Local(_)
            | Expression::Assign(..)
            | Expression::Then(..)
            | Expression::Allocate(_)
            | Expression::And(..)
            | Expression::Or(..)
            | Expression::Conditional(..)
            | Expression::List(..)
            | Expression::Null(_)
            | Expression::Some(_)
            | Expression::IsNull(_)
            | Expression::Unwrap(_)
            | Expression::Count(_)
            | Expression::TextLength(_)
            | Expression::Size(_)
            | Expression::Field(..)
            | Expression::At(..)
            | Expression::IntToFloat(_)
            | Expression::Lookup(_, _, Type::Int | Type::Text, _)
            | Expression::Put(_, _, _, Type::Int | Type::Text)
    )
}

/// Whether the key gives the same each time it is worked out, and does nothing else.
pub(crate) fn is_plain(key: &Expression) -> bool {
    match key {
        Expression::Local(_) | Expression::Int(_) | Expression::Text(_) => true,
        Expression::At(_, key) | Expression::IntToText(key) | Expression::Field(key, ..) => is_plain(key),
        Expression::Binary(_, _, one, other) => is_plain(one) && is_plain(other),
        Expression::Join(parts) => parts.iter().all(is_plain),
        _ => false,
    }
}

/// Puts the take in the place of the read.
fn put(value: &mut Expression, read: &Read) {
    let value = bare_mut(value);
    let (Some(held), Expression::Conditional(none, _, given)) = (read.held, &mut *value) else {
        return put_for(value, read);
    };
    **given = Expression::Replace(held, Box::new(Expression::Null(read.of)));
    if let Expression::IsNull(assigned) = bare_mut(none)
        && let Expression::Assign(_, found) = bare_mut(assigned)
    {
        put_for(bare_mut(found), read);
    }
}

fn put_for(found: &mut Expression, read: &Read) {
    let (Expression::Lookup(_, key, ..) | Expression::Index(_, key, _)) = &mut *found else {
        return;
    };
    let key = std::mem::replace(key, Box::new(Expression::Int(0)));
    *found = Expression::Take(Box::new(read.place.clone()), key, read.kind, read.of);
}

pub(crate) fn bare(mut expression: &Expression) -> &Expression {
    while let Expression::At(_, inner) = expression {
        expression = inner;
    }

    expression
}

fn bare_mut(mut expression: &mut Expression) -> &mut Expression {
    while let Expression::At(_, inner) = expression {
        expression = inner;
    }

    expression
}

/// The expression with nothing that says where it is written.
pub(crate) fn stripped(expression: &Expression) -> Expression {
    fn strip(expression: &mut Expression) {
        while let Expression::At(_, inner) = expression {
            *expression = std::mem::replace(&mut **inner, Expression::Int(0));
        }
        children(expression, &mut |child| {
            if let Child::Expression(expression) = child {
                strip(expression);
            }
        });
    }

    let mut expression = expression.clone();
    strip(&mut expression);

    expression
}
