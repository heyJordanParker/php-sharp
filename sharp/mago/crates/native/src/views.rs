//! Reads `text.substring(from, to)` as the bytes from one place to another, where each character of the text is a byte.
//!
//! The function counts the characters of the text for both ends, and then again to find where they stand. Most texts
//! have one byte for each, which their word says. So a place that takes a part of a text asks for that first, and only
//! calls the function for any other text, or for a range outside of it. Where the part goes into a longer text, or is
//! compared with one, its bytes are read where they are, with no text made of them.

use crate::llvm::borrow::changed_by;
use crate::mir::Binary;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Type;
use crate::splice::Asks;
use crate::splice::Library;
use crate::take::is_plain;
use crate::take::stripped;
use crate::walk::Child;
use crate::walk::children;
use crate::walk::each;
use crate::walk::each_child;
use crate::walk::parts;

pub(crate) fn read(program: &mut Program) {
    let library = Library::of(program);
    if !library.takes_parts() {
        return;
    }
    for (at, function) in program.functions.iter_mut().enumerate() {
        if !library.is_part(at) {
            let Function { body, locals, .. } = function;
            let mut views = Views { library: &library, locals };
            for statement in body {
                parts(statement, &mut |child| views.child(child));
            }
        }
    }
}

struct Views<'program> {
    library: &'program Library,
    locals: &'program mut Vec<Type>,
}

impl Views<'_> {
    fn child(&mut self, child: Child<'_>) {
        match child {
            Child::Statement(statement) => parts(statement, &mut |child| self.child(child)),
            Child::Statements(statements) => {
                for statement in statements {
                    parts(statement, &mut |child| self.child(child));
                }
            }
            child => each_child(child, &mut |expression| self.expression(expression)),
        }
    }

    fn expression(&mut self, expression: &mut Expression) {
        children(expression, &mut |child| self.child(child));
        match expression {
            Expression::Call(called, arguments) if self.library.is_part(called.0) => {
                if let Some(view) = self.view(arguments) {
                    let called = std::mem::replace(expression, Expression::Int(0));
                    let (condition, view) = view;
                    *expression = Expression::Conditional(Box::new(condition), Box::new(view), Box::new(called));
                }
            }
            Expression::Call(called, arguments) => {
                if let Some(asks) = self.library.asks(called.0)
                    && let Some(asked) = self.asked(asks, *called, arguments)
                {
                    *expression = asked;
                }
            }
            Expression::Binary(Binary::Equal | Binary::NotEqual, Type::Text, one, other) => {
                let is_view = |value: &Expression| view_of(value).is_some();
                let is_first = is_view(one) && is_plain(other);
                if is_first || is_plain(one) && is_view(other) {
                    split(expression, is_first);
                }
            }
            _ => {}
        }
    }

    /// What the call asks a text about a literal or about a part of a text, with no text made of it.
    fn asked(&self, asks: Asks, called: FunctionId, arguments: &[Expression]) -> Option<Expression> {
        let [text, other, unread @ ..] = arguments else {
            return None;
        };
        if !unread.iter().all(|value| matches!(value, Expression::Bool(_))) {
            return None;
        }
        if matches!(other, Expression::Text(_)) {
            return Some(Expression::Runtime(asks.whole, Type::Bool, vec![text.clone(), other.clone()]));
        }
        let (condition, part, whole) = view_of(other)?;
        let Expression::Runtime(_, _, taken) = part else {
            return None;
        };
        if !self.is_read(text) {
            return None;
        }
        let of_part = std::iter::once(text).chain(taken).cloned().collect();
        let of_whole = [text, whole].into_iter().chain(unread).cloned().collect();

        Some(Expression::Conditional(
            Box::new(condition.clone()),
            Box::new(Expression::Runtime(asks.part, Type::Bool, of_part)),
            Box::new(Expression::Call(called, of_whole)),
        ))
    }

    /// Whether working the value out only reads, so it gives the same when it is done twice.
    fn is_read(&self, value: &Expression) -> bool {
        match value {
            Expression::Local(_) | Expression::Int(_) | Expression::Text(_) | Expression::Null(_) => true,
            Expression::At(_, value)
            | Expression::Some(value)
            | Expression::Field(value, ..)
            | Expression::Part(value, _)
            | Expression::Count(value)
            | Expression::TextLength(value)
            | Expression::Small(_, value)
            | Expression::Whole(_, value) => self.is_read(value),
            Expression::Index(one, other, _) | Expression::Binary(_, Type::Int, one, other) => {
                self.is_read(one) && self.is_read(other)
            }
            Expression::Call(called, arguments) => {
                self.library.is_length(called.0) && arguments.iter().all(|read| self.is_read(read))
            }
            _ => false,
        }
    }

    /// Whether the range stands in the text, whose characters are a byte each, and the bytes there. The arguments of the
    /// call give the same after this.
    fn view(&mut self, arguments: &mut [Expression]) -> Option<(Expression, Expression)> {
        let [of, from, to] = arguments else {
            return None;
        };
        let text = stripped(of);
        if let Expression::Local(local) = text {
            let mut writes = false;
            for argument in [&*from, &*to] {
                each(argument, &mut |node| changed_by(node, &mut |changed| writes |= changed == local));
            }
            if writes {
                return None;
            }
        } else if ![&text, &*from, &*to].iter().all(|read| self.is_read(read)) {
            return None;
        }
        let mut to = to;
        while let Expression::At(_, inner) = to {
            to = inner;
        }
        let mut hold = |value: &mut Expression| {
            if matches!(value, Expression::Local(_) | Expression::Int(_)) {
                return (value.clone(), value.clone());
            }
            self.locals.push(Type::Int);
            let held = Local(self.locals.len() - 1);
            let given = std::mem::replace(value, Expression::Local(held));

            (Expression::Assign(held, Box::new(given)), Expression::Local(held))
        };
        let (sets_from, from) = hold(from);
        let (sets_to, to) = match to {
            Expression::Some(to) => hold(to),
            Expression::Null(_) => {
                let length = Expression::TextLength(Box::new(text.clone()));

                (length.clone(), length)
            }
            _ => return None,
        };
        let has = Expression::Runtime("sharp_text_has_range", Type::Bool, vec![text.clone(), sets_from, sets_to]);

        Some((has, Expression::Runtime("sharp_text_part", Type::Text, vec![text, from, to])))
    }
}

/// The part of a text and the call that gives it for any other text, where the expression chooses between those.
pub(crate) fn view_of(expression: &Expression) -> Option<(&Expression, &Expression, &Expression)> {
    match expression {
        Expression::At(_, inner) => view_of(inner),
        Expression::Conditional(condition, part, called)
            if matches!(**part, Expression::Runtime("sharp_text_part", ..))
                && matches!(**condition, Expression::Runtime("sharp_text_has_range" | "sharp_text_has_piece", ..)) =>
        {
            Some((condition, part, called))
        }
        _ => None,
    }
}

/// Has the comparison of a view with another text compare what the choice gives in each of its branches.
fn split(compared: &mut Expression, is_first: bool) {
    let Expression::Binary(operator, kind, one, other) = compared else {
        return;
    };
    let (view, text) = if is_first { (&**one, &**other) } else { (&**other, &**one) };
    let Some((condition, part, called)) = view_of(view) else {
        return;
    };
    let compare = |value: &Expression| {
        let (value, text) = (Box::new(value.clone()), Box::new(text.clone()));

        Box::new(if is_first {
            Expression::Binary(*operator, *kind, value, text)
        } else {
            Expression::Binary(*operator, *kind, text, value)
        })
    };
    *compared = Expression::Conditional(Box::new(condition.clone()), compare(part), compare(called));
}
