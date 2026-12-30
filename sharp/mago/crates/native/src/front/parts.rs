//! A loop over the parts of a `string`, as `text.split(",")`, `text.lines()` and `text.characters()` give them. Each turn cuts its own part
//! off, so the program never holds a list of all of them.

use mago_syntax::cst::ForOf;

use super::Body;
use super::Front;
use super::Instance;
use super::Unsupported;
use crate::mir;
use crate::mir::Type;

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

    pub(super) fn each_part(
        &self,
        body: &mut Body<'_>,
        each: &ForOf<'_>,
        cut: Cut,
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
        let next =
            if matches!(cut.ends, End::Character) { "sharp_text_next_character" } else { "sharp_text_next_part" };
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
        self.bind(body, each, vec![(Type::Text, part)], &mut turn)?;
        // The part of the turn before goes, and where nobody kept it, the next one takes its place.
        if let Some(mir::Statement::Set(held, mir::Expression::Runtime(symbol, _, taken))) = turn.last_mut() {
            *symbol = next;
            taken.push(mir::Expression::Replace(*held, Box::new(mir::Expression::Null(Type::Text))));
        }
        turn.append(&mut self.turn(body, each.label.as_ref(), std::slice::from_ref(each.body))?);
        body.scopes.pop();
        written.push(mir::Statement::Set(text, cut.text));
        written.push(mir::Statement::Set(start, first));
        // No part starts after the last one.
        let zero = Box::new(mir::Expression::Int(0));
        let condition = mir::Expression::Binary(mir::Binary::GreaterOrEqual, Type::Int, Box::new(local(start)), zero);
        written.push(mir::Statement::Loop {
            condition,
            body: turn,
            step: vec![mir::Statement::Set(start, after)],
            test_first: true,
        });

        Ok(())
    }
}
