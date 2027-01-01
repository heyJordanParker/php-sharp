//! Takes a `List`, a `Map` or a `string` out of its place where the code writes it back there, so what changes it in
//! between changes it where it is and copies nothing.
//!
//! `let held = lists[key] ?? []; held.add(item); lists[key] = held;` reads a list the map holds too, so adding to it
//! would copy it. Nothing looks at the entry before the write, so the read takes the list and leaves null. Where what
//! runs before the change can throw, the map keeps the list until right before the change.

use crate::mir::Binary;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::mir::Unary;
use crate::walk::Child;
use crate::walk::Node;
use crate::walk::blocks;
use crate::walk::children;
use crate::walk::each;
use crate::walk::each_in;

/// Takes what each function of the program reads and writes back.
pub(crate) fn take(program: &mut Program) {
    let calm: Vec<bool> = program.functions.iter().map(only_writes_fields).collect();
    // Other threads read a class's statics while a function runs, so nothing is taken out of them.
    let shared: Vec<bool> = program.classes.iter().map(|class| class.shared).collect();
    for function in &mut program.functions {
        let mut uses = vec![0; function.locals.len()];
        each_in(&function.body, &mut |node| {
            if let Node::Expression(Expression::Local(local) | Expression::Assign(local, _)) = node {
                uses[local.0] += 1;
            }
        });
        let mut taker = Taker { uses, calm: &calm, shared: &shared, locals: &mut function.locals };
        taker.block(&mut function.body, false);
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

struct Taker<'function> {
    /// How often each local is named.
    uses: Vec<usize>,
    /// Which functions [`only_writes_fields`].
    calm: &'function [bool],
    /// Which classes hold statics that other threads change.
    shared: &'function [bool],
    locals: &'function mut Vec<Type>,
}

impl Taker<'_> {
    /// `caught` says whether a `try` of the function can take what the statements throw.
    fn block(&mut self, statements: &mut Vec<Statement>, caught: bool) {
        let mut at = 0;
        while at < statements.len() {
            if let Some((local, found)) = found_in(&statements[at], &self.uses, self.locals) {
                self.reach(statements, at, local, &found, caught);
            }
            let caught = caught || matches!(&statements[at], Statement::Try { .. });
            blocks(&mut statements[at], &mut |statements| self.block(statements, caught));
            at += 1;
        }
    }

    fn is_shared(&self, place: &Place) -> bool {
        match place {
            Place::Local(_) => false,
            Place::Field(_, class, _) => self.shared[class.0],
            Place::Element(outer, _) => self.is_shared(outer),
        }
    }

    /// Takes what the statement at `at` reads into the local, there or right before what changes it, where the
    /// statements after it write it back.
    fn reach(&mut self, statements: &mut Vec<Statement>, at: usize, local: Local, read: &Read, caught: bool) {
        if self.is_shared(&read.place) {
            return;
        }
        let Some(names) = names_of(local, read) else {
            return;
        };
        // The program's code can write a field that the key is read from, too.
        let is_own = matches!(read.place, Place::Local(_)) && !names.reads_field;
        let (before, after) = statements.split_at_mut(at + 1);
        let Some(reads) = before.last_mut() else {
            return;
        };
        let Some(back) = written_back(after, local, read, &names) else {
            // `if (held != null) { …; map[key] = held; }` writes back all that the read can take.
            if let Some(Statement::If { condition, then, .. }) = after.iter_mut().find(|one| !is_line(one))
                && is_there(condition, local)
                && let Some(back) = written_back(then, local, read, &names)
            {
                if read.key.is_some() && back > 0 && (is_own && !caught || !may_throw(&then[..back], self.calm, is_own))
                {
                    put_in(reads, read);
                } else {
                    self.release(then, back, reads, local, read, is_own);
                }
            }

            return;
        };
        if read.key.is_some() && back > 0 && (is_own && !caught || !may_throw(&after[..back], self.calm, is_own)) {
            return put_in(reads, read);
        }
        let mut rest = statements.split_off(at + 1);
        if let Some(reads) = statements.last_mut() {
            self.release(&mut rest, back, reads, local, read, is_own);
        }
        statements.append(&mut rest);
    }

    /// Has the place let go of what `reads` read into the local, right before the first of the statements up to `back`
    /// that changes it, where nothing from there on can throw.
    fn release(
        &mut self,
        statements: &mut Vec<Statement>,
        back: usize,
        reads: &mut Statement,
        local: Local,
        read: &Read,
        is_own: bool,
    ) {
        let known = self.locals.len();
        let mut until = statements[..back].to_vec();
        if !self.let_go(&mut until, local, read, is_own) {
            self.locals.truncate(known);
            return;
        }
        statements.splice(..back, until);
        if let (Some(held), Statement::Set(_, value)) = (read.held, reads)
            && let Expression::Conditional(_, _, given) = bare_mut(value)
        {
            **given = Expression::Replace(held, Box::new(Expression::Null(read.of)));
        }
    }

    fn let_go(&mut self, statements: &mut Vec<Statement>, local: Local, read: &Read, is_own: bool) -> bool {
        let Some(first) = statements.iter().position(|statement| changes(std::slice::from_ref(statement), local))
        else {
            return true;
        };
        if may_throw(&statements[first + 1..], self.calm, is_own) {
            return false;
        }
        let mut before = Vec::new();
        match &mut statements[first] {
            Statement::If { condition, then, otherwise } if !changes_in(condition, local) => {
                return self.let_go(then, local, read, is_own) && self.let_go(otherwise, local, read, is_own);
            }
            Statement::Evaluate(put) => {
                if let Expression::Put(_, _, Some(value), _) = bare_mut(put)
                    && let Some(kind) = number(value)
                {
                    self.locals.push(kind);
                    let worked = Local(self.locals.len() - 1);
                    let value = std::mem::replace(&mut **value, Expression::Local(worked));
                    before.push(Statement::Set(worked, value));
                }
            }
            _ => {}
        }
        if may_throw(&statements[first..=first], self.calm, is_own) {
            return false;
        }
        let taken = match (&read.key, &read.place) {
            (Some(key), place) => Expression::Take(Box::new(place.clone()), Box::new(key.clone()), read.kind, read.of),
            (None, Place::Field(object, class, index)) => {
                let nothing = Expression::Null(read.of);

                Expression::SetField(Box::new(object.clone()), *class, *index, Box::new(nothing))
            }
            _ => return false,
        };
        before.push(Statement::Evaluate(taken));
        statements.splice(first..first, before);

        true
    }
}

/// The type of the number that the expression works out from others.
fn number(value: &Expression) -> Option<Type> {
    match bare(value) {
        Expression::Binary(operator, kind @ (Type::Int | Type::Float), ..) if !is_comparison(*operator) => Some(*kind),
        _ => None,
    }
}

const fn is_comparison(operator: Binary) -> bool {
    matches!(
        operator,
        Binary::Equal
            | Binary::NotEqual
            | Binary::Less
            | Binary::LessOrEqual
            | Binary::Greater
            | Binary::GreaterOrEqual
    )
}

const fn is_line(statement: &Statement) -> bool {
    matches!(statement, Statement::Line(_))
}

/// Whether the condition is that the local holds something.
fn is_there(condition: &Expression, local: Local) -> bool {
    matches!(bare(condition), Expression::Unary(Unary::Not, missing) if is_missing(missing, local))
}

fn is_missing(condition: &Expression, local: Local) -> bool {
    matches!(bare(condition), Expression::IsNull(held) if *bare(held) == Expression::Local(local))
}

/// Whether the statements change the list, the map or the text that the local holds.
fn changes(statements: &[Statement], local: Local) -> bool {
    let mut changes = false;
    each_in(statements, &mut |node| {
        changes |= node.changes().is_some_and(|place| is_same_root(place, &Place::Local(local)))
    });

    changes
}

fn changes_in(expression: &Expression, local: Local) -> bool {
    let mut changes = false;
    each(expression, &mut |node| {
        changes |= node.changes().is_some_and(|place| is_same_root(place, &Place::Local(local)))
    });

    changes
}

/// A read of an entry or an element, by the place that holds what it is in, or of all that a field holds.
struct Read {
    place: Place,
    /// What is read of the place, or none where all of it is.
    key: Option<Expression>,
    /// The type of the key of a table, and none for an index of a list.
    kind: Option<Type>,
    of: Type,
    /// The local that holds what was read while null is given another value.
    held: Option<Local>,
}

/// The read that the statement gives a local, and that local.
fn found_in(statement: &Statement, uses: &[usize], locals: &[Type]) -> Option<(Local, Read)> {
    match statement {
        Statement::Set(local, value) => {
            Some((*local, read(value, uses).or_else(|| read_whole(value, locals[local.0]))?))
        }
        Statement::If { condition, then, otherwise } => read_or_put(condition, then, otherwise),
        _ => None,
    }
}

/// The read of all that a field holds, which is of the type.
fn read_whole(value: &Expression, of: Type) -> Option<Read> {
    let Expression::Field(object, class, index) = bare(value) else {
        return None;
    };
    let Expression::Local(object) = bare(object) else {
        return None;
    };
    let place = Place::Field(Expression::Local(*object), *class, *index);

    is_copied(of).then_some(Read { place, key: None, kind: None, of, held: None })
}

/// Whether code that changes a value of the type copies it for another holder.
const fn is_copied(of: Type) -> bool {
    matches!(of, Type::List(_) | Type::Table { .. } | Type::Text)
}

/// The read of an entry that `map.getOrPut(key, () => [])` makes where there is none.
fn read_or_put(condition: &Expression, then: &[Statement], otherwise: &[Statement]) -> Option<(Local, Read)> {
    let Expression::Has(_, key, _) = bare(condition) else {
        return None;
    };
    let ([Statement::Set(local, value)], [Statement::Set(other, made)]) = (then, otherwise) else {
        return None;
    };
    let Expression::Then(_, again) = bare(made) else {
        return None;
    };
    let mut found = read(value, &[])?;
    let asked = match bare(key) {
        Expression::Assign(kept, key) if found.key == Some(Expression::Local(*kept)) => key,
        key if Some(stripped(key)) == found.key => key,
        _ => return None,
    };
    if local != other || stripped(value) != stripped(again) || !is_plain(asked) {
        return None;
    }
    found.key = Some(stripped(asked));

    Some((*local, found))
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
            if *bare(given) != Expression::Local(*held) || uses.get(held.0) != Some(&2) {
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

    (is_copied(of) && is_plain(key)).then(|| Read { place, key: Some(stripped(key)), kind, of, held })
}

/// What the key of a read is worked out from.
struct Names {
    locals: Vec<Local>,
    reads_field: bool,
}

fn names_of(local: Local, read: &Read) -> Option<Names> {
    let mut names = Names { locals: vec![], reads_field: false };
    if let Some(key) = &read.key {
        each(key, &mut |node| match node {
            Node::Expression(Expression::Local(name)) => names.locals.push(*name),
            Node::Expression(Expression::Field(..)) => names.reads_field = true,
            _ => {}
        });
    } else if let Place::Field(Expression::Local(object), ..) = &read.place {
        names.locals.push(*object);
    }

    (!names.locals.contains(&local) && read.place != Place::Local(local)).then_some(names)
}

/// Which of the statements writes what the local holds back to the place of the read, where nothing before it looks at
/// the place or changes what says where it is. A throw before it would leave the place empty, which nobody sees where
/// the function's own local is the place.
fn written_back(statements: &[Statement], local: Local, read: &Read, names: &Names) -> Option<usize> {
    let names = &names.locals;
    for (at, statement) in statements.iter().enumerate() {
        if writes_back(statement, local, read) {
            return Some(at);
        }
        // Where the read found nothing, it took nothing.
        if let Statement::If { condition, then, otherwise } = statement
            && otherwise.is_empty()
            && is_missing(condition, local)
            && matches!(then.last(), Some(Statement::Return(_) | Statement::Throw(_)))
        {
            continue;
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
            return None;
        }
    }

    None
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
    let Some(asked) = &read.key else {
        return matches!(bare(write), Expression::SetField(object, class, index, value)
            if Place::Field(stripped(object), *class, *index) == read.place
                && *bare(value) == Expression::Local(local));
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

    let key = match bare(key) {
        // A write keeps its index for what reads the element after it.
        Expression::Assign(_, index) => stripped(index),
        key => stripped(key),
    };

    held == read.place && kind == read.kind && key == *asked && *bare(value) == Expression::Local(local)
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
    matches!(expression, Expression::Binary(operator, Type::Int | Type::Float | Type::Bool, ..) if is_comparison(*operator))
        || matches!(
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
                | Expression::Unary(Unary::Not, _)
                | Expression::Put(_, _, _, Type::Int | Type::Text)
                | Expression::Remove(_, _, Type::Int | Type::Text)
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

/// Puts the take in the place of each read of the statement.
fn put_in(statement: &mut Statement, read: &Read) {
    match statement {
        Statement::Set(_, value) => match bare_mut(value) {
            Expression::Then(_, value) => put(value, read),
            value => put(value, read),
        },
        Statement::If { then, otherwise, .. } => {
            then.iter_mut().chain(otherwise).for_each(|statement| put_in(statement, read));
        }
        _ => {}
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

pub(crate) fn bare_mut(mut expression: &mut Expression) -> &mut Expression {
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
