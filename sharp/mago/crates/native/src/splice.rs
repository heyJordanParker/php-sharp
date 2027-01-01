//! A text that takes the place of itself with other characters in it changes where it is.
//!
//! `text = text.substring(0, at) + word + text.substring(at)` makes four texts, the size of the whole one each, where
//! only what stands after `at` has to move. So the runtime moves that alone, where nothing else holds the text and each
//! of its characters is a byte. For any other text the code runs as it is written.

use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::take::bare;
use crate::take::is_plain;
use crate::take::stripped;

/// Has each statement of the program that puts characters into a text, or takes some out, do so in the text.
pub(crate) fn splice(program: &mut Program) {
    let library = Library::of(program);
    if !library.takes_parts() {
        return;
    }
    for function in &mut program.functions {
        let locals = &mut function.locals;
        statements(&mut function.body, &library, locals);
    }
}

/// Which functions are the library's `substring` and `length`, and which ask one text about another.
pub(crate) struct Library {
    part: Vec<bool>,
    length: Vec<bool>,
    asks: Vec<Option<Asks>>,
}

/// The runtime's function that asks one text about another, and the one that asks it about a part of another.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Asks {
    pub(crate) whole: &'static str,
    pub(crate) part: &'static str,
}

const ASKS: [Asks; 3] = [
    Asks { whole: "sharp_str_contains", part: "sharp_text_contains_part" },
    Asks { whole: "sharp_str_starts_with", part: "sharp_text_starts_with_part" },
    Asks { whole: "sharp_str_ends_with", part: "sharp_text_ends_with_part" },
];

/// What the function asks its first text about its second, if it does no more.
fn asked(function: &Function) -> Option<Asks> {
    let [Statement::Return(Some(value))] = function.body.as_slice() else {
        return None;
    };
    let Expression::Runtime(symbol, Type::Bool, taken) = bare(value) else {
        return None;
    };
    let is_given = taken.iter().map(bare).eq([&Expression::Local(Local(0)), &Expression::Local(Local(1))]);

    ASKS.into_iter().find(|asks| is_given && asks.whole == *symbol)
}

fn statements(body: &mut [Statement], library: &Library, locals: &mut Vec<Type>) {
    for statement in body {
        match statement {
            Statement::If { then, otherwise, .. } => {
                statements(then, library, locals);
                statements(otherwise, library, locals);
            }
            Statement::Loop { body, step, .. } => {
                statements(body, library, locals);
                statements(step, library, locals);
            }
            Statement::ForEach { body, .. } => statements(body, library, locals),
            Statement::Try { body, catches, finally } => {
                statements(body, library, locals);
                for catch in catches {
                    statements(&mut catch.body, library, locals);
                }
                statements(finally, library, locals);
            }
            _ => {
                if let Some(spliced) = spliced(statement, library, locals) {
                    *statement = spliced;
                }
            }
        }
    }
}

/// The text the statement writes, and what it writes.
fn written(statement: &Statement) -> Option<(Place, Expression, &Expression)> {
    let value = match statement {
        Statement::Set(local, value) => return Some((Place::Local(*local), Expression::Local(*local), value)),
        Statement::Evaluate(value) => value,
        _ => return None,
    };
    let mut value = value;
    while let Expression::At(_, inner) = value {
        value = inner;
    }
    match value {
        Expression::Assign(local, value) => Some((Place::Local(*local), Expression::Local(*local), value)),
        Expression::SetField(object, class, field, value) => {
            let object = stripped(object);
            matches!(object, Expression::Local(_)).then(|| {
                let read = Expression::Field(Box::new(object.clone()), *class, *field);

                (Place::Field(object, *class, *field), read, &**value)
            })
        }
        _ => None,
    }
}

fn spliced(statement: &Statement, library: &Library, locals: &mut Vec<Type>) -> Option<Statement> {
    let (place, text, value) = written(statement)?;
    let mut parts = Vec::new();
    joined(value, &mut parts);
    let (first, rest) = parts.split_first()?;
    let (last, between) = rest.split_last()?;
    let start = library.part_of(first, &text).filter(|(from, _)| *from == Expression::Int(0))?.1?;
    let (end, None) = library.part_of(last, &text)? else {
        return None;
    };
    if !is_plain(&start) || !library.is_plain(&end) || !between.iter().all(|part| library.is_plain(part)) {
        return None;
    }
    let mut held = |value: &Expression| {
        locals.push(Type::Int);
        let local = Local(locals.len() - 1);

        (Expression::Assign(local, Box::new(value.clone())), Expression::Local(local))
    };
    let has = |from: Expression, to: Expression| {
        Expression::Runtime("sharp_text_has_range", Type::Bool, vec![text.clone(), from, to])
    };
    let (sets_start, start_held) = held(&start);
    let (condition, end_held) = if start == end {
        (has(sets_start, start_held.clone()), start_held.clone())
    } else {
        let (sets_end, end_held) = held(&end);
        let fits = has(Expression::Int(0), sets_start);

        (Expression::And(Box::new(fits), Box::new(has(start_held.clone(), sets_end))), end_held)
    };
    let put = Expression::Join(between.iter().map(|part| (*part).clone()).collect());
    let change = Expression::Mutate("sharp_text_splice", Box::new(place), vec![start_held, end_held, put], None);

    Some(Statement::If { condition, then: vec![Statement::Evaluate(change)], otherwise: vec![statement.clone()] })
}

/// The parts of a `string` put together.
fn joined<'body>(value: &'body Expression, parts: &mut Vec<&'body Expression>) {
    match value {
        Expression::At(_, value) => joined(value, parts),
        Expression::Join(held) => held.iter().for_each(|part| joined(part, parts)),
        part => parts.push(part),
    }
}

impl Library {
    pub(crate) fn of(program: &Program) -> Self {
        let named = |name: &[u8]| -> Vec<bool> {
            let ends = |function: &Function| function.name == name;

            program.functions.iter().map(ends).collect()
        };

        Self {
            part: named(b"StringMembers::substring"),
            length: named(b"StringMembers::length"),
            asks: program.functions.iter().map(asked).collect(),
        }
    }

    /// Whether the program takes a part of a text anywhere.
    pub(crate) fn takes_parts(&self) -> bool {
        self.part.contains(&true)
    }

    pub(crate) fn is_part(&self, function: usize) -> bool {
        self.part[function]
    }

    /// What the function asks one text about another.
    pub(crate) fn asks(&self, function: usize) -> Option<Asks> {
        self.asks[function]
    }

    /// Whether the function gives how many characters a text has.
    pub(crate) fn is_length(&self, function: usize) -> bool {
        self.length[function]
    }

    /// From where to where the expression takes characters of the text, to its end where the second is none.
    fn part_of(&self, expression: &Expression, text: &Expression) -> Option<(Expression, Option<Expression>)> {
        let Expression::Call(called, arguments) = expression else {
            return None;
        };
        let [of, from, to] = arguments.as_slice() else {
            return None;
        };
        if !self.part[called.0] || stripped(of) != *text {
            return None;
        }
        let to = match stripped(to) {
            Expression::Some(to) => Some(*to),
            Expression::Null(_) => None,
            _ => return None,
        };

        Some((stripped(from), to))
    }

    /// Whether working the value out does nothing else, and gives the same each time.
    fn is_plain(&self, value: &Expression) -> bool {
        match value {
            Expression::At(_, value) => self.is_plain(value),
            Expression::Binary(_, _, one, other) => self.is_plain(one) && self.is_plain(other),
            Expression::Call(called, arguments) => self.length[called.0] && arguments.iter().all(is_plain),
            value => is_plain(value),
        }
    }
}
