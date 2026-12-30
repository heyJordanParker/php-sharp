//! A loop over the parts of a `string`, as `text.split(",")`, `text.lines()` and `text.characters()` give them. Each turn cuts its own part
//! off, so the program never holds a list of all of them.

use mago_syntax::cst::ForOf;

use super::Body;
use super::Front;
use super::Instance;
use super::Unsupported;
use crate::mir;
use crate::mir::Type;
use crate::walk::Child;
use crate::walk::Node;
use crate::walk::children;
use crate::walk::each_in;
use crate::walk::parts;

/// What a loop reads the parts of, and how it finds where each of them ends.
pub(super) struct Cut {
    text: mir::Expression,
    ends: End,
}

/// What stands between two parts.
enum End {
    Delimiter(Vec<u8>),
    Line,
    /// Nothing, since each part is one character.
    Character,
}

/// How a turn reads its part.
#[derive(Default)]
struct Reads {
    all: usize,
    /// How often it only compares the part, or adds it to a text, which reads the bytes where they are.
    in_place: usize,
    /// Whether a loop inside the turn reads it otherwise.
    again: bool,
}

impl Reads {
    fn of(turn: &[mir::Statement], held: mir::Local) -> Self {
        let mut found = Self::default();
        let mut depth = 0usize;
        let is_held = |mut value: &mir::Expression| {
            while let mir::Expression::At(_, inner) = value {
                value = inner;
            }

            usize::from(*value == mir::Expression::Local(held))
        };
        each_in(turn, &mut |node| match node {
            Node::Entered => depth += 1,
            Node::Left => depth -= 1,
            Node::Expression(mir::Expression::Local(local)) if *local == held => {
                found.all += 1;
                found.again |= depth > 0;
            }
            Node::Expression(mir::Expression::Join(parts)) => {
                found.in_place += parts.iter().map(is_held).sum::<usize>()
            }
            Node::Expression(mir::Expression::Binary(
                mir::Binary::Equal | mir::Binary::NotEqual,
                Type::Text,
                one,
                other,
            )) => found.in_place += is_held(one) + is_held(other),
            _ => {}
        });

        found
    }

    /// Whether the turn needs the part as a text of its own at most so often.
    const fn are_few(&self, most: usize) -> bool {
        self.all == self.in_place || !self.again && self.all - self.in_place <= most
    }
}

/// Has the turn read the part where it stands in the text it is cut from.
fn put(child: Child<'_>, held: mir::Local, part: &mir::Expression) {
    match child {
        Child::Expression(expression) if *expression == mir::Expression::Local(held) => *expression = part.clone(),
        Child::Expression(expression) => children(expression, &mut |child| put(child, held, part)),
        Child::Place(mir::Place::Field(object, ..)) => put(Child::Expression(object), held, part),
        Child::Place(mir::Place::Element(outer, index)) => {
            put(Child::Place(outer), held, part);
            put(Child::Expression(index), held, part);
        }
        Child::Place(mir::Place::Local(_)) => {}
        Child::Statement(statement) => parts(statement, &mut |child| put(child, held, part)),
        Child::Statements(statements) => {
            for statement in statements {
                parts(statement, &mut |child| put(child, held, part));
            }
        }
    }
}

impl Front<'_, '_> {
    /// What `parts`, a list a loop reads, is cut from, where it is `split`, `lines` or `characters` of a
    /// `string`.
    pub(super) fn cut_of(&self, body: &Body<'_>, parts: &mir::Expression) -> Option<Cut> {
        let mut called = parts;
        while let mir::Expression::At(_, inner) = called {
            called = inner;
        }
        let mir::Expression::Call(function, arguments) = called else {
            return None;
        };
        let members = Instance { class: b"sharp\\text\\stringmembers".to_vec(), arguments: Vec::new() };
        let is = |name: &[u8]| {
            self.method_of(body.tables, &members, name, Vec::new()).is_some_and(|method| method.id == *function)
        };
        match arguments.as_slice() {
            // An empty delimiter splits a text into its characters, which only the method does.
            [text, delimiter, mir::Expression::Int(0)] if is(b"split") => match delimiter {
                mir::Expression::Text(delimiter) if !delimiter.is_empty() => {
                    Some(Cut { text: text.clone(), ends: End::Delimiter(delimiter.clone()) })
                }
                _ => None,
            },
            [text] if is(b"lines") => Some(Cut { text: text.clone(), ends: End::Line }),
            [text] if is(b"characters") => Some(Cut { text: text.clone(), ends: End::Character }),
            _ => None,
        }
    }

    /// A loop over the parts of a text, or over their entries where `is_numbered` says so.
    pub(super) fn each_part(
        &self,
        body: &mut Body<'_>,
        each: &ForOf<'_>,
        cut: Cut,
        is_numbered: bool,
        written: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        let [text, start, end] = [Type::Text, Type::Int, Type::Int].map(|kind| body.temporary(kind));
        let local = mir::Expression::Local;
        let asked = |symbol, gives, taken| mir::Expression::Runtime(symbol, gives, taken);
        // A text without a character has no part, where any other cut gives one empty part.
        let first = match cut.ends {
            End::Character => {
                let length = Box::new(mir::Expression::TextLength(Box::new(local(text))));
                let empty =
                    mir::Expression::Binary(mir::Binary::Equal, Type::Int, length, Box::new(mir::Expression::Int(0)));
                let [none, some] = [-1, 0].map(|start| Box::new(mir::Expression::Int(start)));

                mir::Expression::Conditional(Box::new(empty), none, some)
            }
            _ => mir::Expression::Int(0),
        };
        let is_character = matches!(cut.ends, End::Character);
        let whole = if is_character { asked("sharp_text_readable", Type::Text, vec![cut.text]) } else { cut.text };
        let (ends, after) = match cut.ends {
            End::Delimiter(delimiter) => {
                let length = mir::Expression::Int(delimiter.len() as i64);
                let taken = vec![local(text), mir::Expression::Text(delimiter), local(start)];
                let next = asked("sharp_text_after", Type::Int, vec![local(text), local(end), length]);

                (asked("sharp_text_until", Type::Int, taken), next)
            }
            End::Character => (
                asked("sharp_text_character_end", Type::Int, vec![local(text), local(start)]),
                asked("sharp_text_after", Type::Int, vec![local(text), local(end), mir::Expression::Int(0)]),
            ),
            End::Line => (
                asked("sharp_text_line_end", Type::Int, vec![local(text), local(start)]),
                asked("sharp_text_line_after", Type::Int, vec![local(text), local(end)]),
            ),
        };
        let part = asked("sharp_text_part", Type::Text, vec![local(text), local(start), local(end)]);
        let mut turn = vec![mir::Statement::Set(end, ends)];
        let number = is_numbered.then(|| body.temporary(Type::Int));
        let mut values: Vec<_> = number.into_iter().map(|number| (Type::Int, local(number))).collect();
        values.push((Type::Text, part.clone()));
        self.bind(body, each, values, &mut turn)?;
        let mut run = self.turn(body, each.label.as_ref(), std::slice::from_ref(each.body))?;
        body.scopes.pop();
        if let Some(mir::Statement::Set(held, mir::Expression::Runtime(symbol, _, taken))) = turn.last_mut() {
            // The text of one byte is there already, so making it again costs nothing.
            let most = if is_character { 3 } else { 1 };
            if each.is_const() && Reads::of(&run, *held).are_few(most) {
                for statement in &mut run {
                    parts(statement, &mut |child| put(child, *held, &part));
                }
                turn.pop();
            } else if !is_character {
                // The part of the turn before goes, and where nobody kept it, the next one takes its place.
                *symbol = "sharp_text_next_part";
                taken.push(mir::Expression::Replace(*held, Box::new(mir::Expression::Null(Type::Text))));
            }
        }
        turn.append(&mut run);
        written.push(mir::Statement::Set(text, whole));
        written.push(mir::Statement::Set(start, first));
        // No part starts after the last one.
        let zero = Box::new(mir::Expression::Int(0));
        let condition = mir::Expression::Binary(mir::Binary::GreaterOrEqual, Type::Int, Box::new(local(start)), zero);
        let mut step = vec![mir::Statement::Set(start, after)];
        if let Some(number) = number {
            let one = Box::new(mir::Expression::Int(1));
            let next = mir::Expression::Binary(mir::Binary::Add, Type::Int, Box::new(local(number)), one);
            written.push(mir::Statement::Set(number, mir::Expression::Int(0)));
            step.push(mir::Statement::Set(number, next));
        }
        written.push(mir::Statement::Loop { condition, body: turn, step, test_first: true });

        Ok(())
    }
}
