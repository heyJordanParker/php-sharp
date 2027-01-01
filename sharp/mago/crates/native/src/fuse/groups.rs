//! `list.groupBy(…).map(same => same.count())` as one loop that counts, with no `List` for each group.

use super::pieces::bare;
use crate::mir::Binary;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Statement;
use crate::mir::Type;

/// Whether the function maps a `List` with its second parameter.
pub(super) fn maps(function: &Function) -> bool {
    let [
        Statement::Set(made, Expression::List(..)),
        Statement::Set(..),
        Statement::Loop { body, .. },
        Statement::Return(Some(Expression::Local(given))),
    ] = function.body.as_slice()
    else {
        return false;
    };
    let [Statement::Set(held, _), Statement::Append(Place::Local(to), Expression::Invoke(0, _, taken))] =
        body.as_slice()
    else {
        return false;
    };

    super::walks(function).is_some()
        && made == given
        && made == to
        && *taken == [Expression::Local(Local(1)), Expression::Local(*held)]
}

/// Whether the function value gives how many elements its parameter has.
pub(super) fn is_count(lambda: &Function) -> bool {
    matches!(lambda.body.as_slice(), [Statement::Return(Some(value))]
        if matches!(bare(value), Expression::Count(list) if **list == Expression::Local(Local(1))))
}

/// The function that gives how many elements each group has that `groups` makes, where that is all it does.
pub(super) fn counted(groups: &Function) -> Option<Function> {
    let (at, ..) = super::walks(groups)?;
    let mut counts = groups.clone();
    counts.name.extend(b".count");
    counts.returns = Some(Type::List(Element::Word));
    let [Statement::Set(made, Expression::Table { values, entries, .. }), .., Statement::Return(Some(given))] =
        counts.body.as_mut_slice()
    else {
        return None;
    };
    let made = *made;
    if !entries.is_empty() || *given != Expression::Local(made) {
        return None;
    }
    *values = Element::Word;
    *given = Expression::Values(Box::new(Expression::Local(made)), Type::Int, None);
    let Statement::Loop { body, .. } = &mut counts.body[at] else {
        return None;
    };
    let [_, Statement::Set(key, _), taken, new, Statement::Append(Place::Local(more), _), put] = body.as_slice() else {
        return None;
    };
    let (
        Statement::Set(group, Expression::Take(from, by, Some(kind), _)),
        Statement::If { condition, then, otherwise },
    ) = (taken, new)
    else {
        return None;
    };
    let Statement::Evaluate(Expression::Put(to, under, Some(value), _)) = put else {
        return None;
    };
    let (key, group, kind) = (*key, *group, *kind);
    let is = |expression: &Expression, local: Local| *expression == Expression::Local(local);
    let is_whole = **from == Place::Local(made)
        && **to == Place::Local(made)
        && is(by, key)
        && is(under, key)
        && is(value, group)
        && *more == group
        && *condition == Expression::IsNull(Box::new(Expression::Local(group)))
        && matches!(then.as_slice(), [Statement::Set(held, Expression::List(_, none))] if *held == group && none.is_empty())
        && otherwise.is_empty();
    if !is_whole {
        return None;
    }
    let read = |local: Local| Box::new(Expression::Local(local));
    let known = Expression::Conditional(
        Box::new(Expression::IsNull(read(group))),
        Box::new(Expression::Int(0)),
        Box::new(Expression::Unwrap(read(group))),
    );
    let more = Expression::Binary(Binary::Add, Type::Int, Box::new(known), Box::new(Expression::Int(1)));
    body.truncate(2);
    body.push(Statement::Set(group, Expression::Lookup(read(made), read(key), kind, Type::Int)));
    body.push(Statement::Evaluate(Expression::Put(
        Box::new(Place::Local(made)),
        read(key),
        Some(Box::new(more)),
        kind,
    )));
    counts.locals[group.0] = Type::MaybeInt;
    if let Type::Table { values, .. } = &mut counts.locals[made.0] {
        *values = Element::Word;
    }

    Some(counts)
}

/// The call that groups the list whose groups the expression is, with what it is given.
pub(super) fn grouped(expression: &Expression) -> Option<(FunctionId, &[Expression])> {
    let Expression::Values(table, _, None) = bare(expression) else {
        return None;
    };
    let Expression::Call(groups, taken) = bare(table) else {
        return None;
    };

    Some((*groups, taken))
}
