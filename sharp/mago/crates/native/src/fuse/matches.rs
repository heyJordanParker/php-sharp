//! `Regex.matchAll` and `Regex.split`, as the loop that a walk over the matches can run in.
//!
//! A match is a `Map` of its groups, which is far more than the few numbers that say where they stand. So the runtime
//! finds where every match is first, as an error of the pattern shows before any of them does, and each turn makes the
//! `Map` of its own match.

use super::pieces::bare;
use crate::builtins::GROUPS;
use crate::builtins::SETS;
use crate::mir::Binary;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk::Child;
use crate::walk::Node;
use crate::walk::children;
use crate::walk::each_in;
use crate::walk::parts;

/// What finds the matches and gives them, and what finds and gives their places instead.
const MATCH: (&str, &str) = ("sharp_preg_match_sets", "sharp_preg_match_places");
const TAKE: (&str, &str) = ("sharp_preg_sets", "sharp_preg_places");
const SPLIT: (&str, &str) = ("sharp_preg_split", "sharp_preg_split_places");

/// How many bytes a number of the places takes, as the runtime writes them.
const WIDE: i64 = 5;

/// What a pattern gives of a text.
#[derive(Clone, Copy)]
enum Of {
    /// Each match.
    Matches,
    /// Each part between two matches.
    Parts,
}

/// The function that gives every match of a pattern, or what is between them, where it does nothing else.
pub(super) struct Matched {
    of: Of,
    pattern: Expression,
    text: Expression,
}

pub(super) fn matched(function: &Function) -> Option<Matched> {
    let of = match function.name.as_slice() {
        name if name.ends_with(b"::matchAll") => Of::Matches,
        name if name.ends_with(b"::split") => Of::Parts,
        _ => return None,
    };
    if function.returns != Some(SETS) || function.parameters != 2 {
        return None;
    }
    let mut found = None;
    each_in(&function.body, &mut |node| {
        if let Node::Expression(Expression::Runtime(symbol, _, taken)) = node
            && *symbol == of.symbols().0
            && let [pattern, text] = taken.as_slice()
        {
            found = Some(Matched { of, pattern: bare(pattern).clone(), text: bare(text).clone() });
        }
    });

    found.filter(|Matched { pattern, text, .. }| {
        matches!(pattern, Expression::Field(object, ..) if **object == Expression::Local(Local(0)))
            && *text == Expression::Local(Local(1))
    })
}

impl Of {
    const fn symbols(self) -> (&'static str, &'static str) {
        match self {
            Self::Matches => MATCH,
            Self::Parts => SPLIT,
        }
    }
}

impl Matched {
    /// The function that gives where the matches or the parts are, which throws where [`matched`]'s function does.
    pub(super) fn places(&self, function: &Function) -> Option<Function> {
        let mut places = function.clone();
        places.returns = Some(Type::Text);
        places.locals.iter_mut().filter(|kind| **kind == SETS).for_each(|kind| *kind = Type::Text);
        match self.of {
            Of::Matches => {
                for statement in &mut places.body {
                    parts(statement, &mut |child| place(child));
                }
            }
            Of::Parts => {
                let mut thrown = None;
                each_in(&function.body, &mut |node| {
                    if let Node::Expression(Expression::Throw(error, _)) = node {
                        thrown = Some(error.as_ref().clone());
                    }
                });
                let held = Local(places.locals.len());
                places.locals.push(Type::Text);
                let taken = vec![self.pattern.clone(), self.text.clone()];
                let found = Expression::Runtime(SPLIT.1, Type::Text, taken);
                places.body = vec![
                    Statement::Set(held, found),
                    Statement::If {
                        condition: Expression::IsNull(Box::new(Expression::Local(held))),
                        then: vec![Statement::Throw(thrown?)],
                        otherwise: Vec::new(),
                    },
                    Statement::Return(Some(Expression::Local(held))),
                ];
            }
        }

        Some(places)
    }

    /// The function that makes each match or part from its place, with the parameters of the one it stands for.
    pub(super) fn walk(self, function: &Function, places: FunctionId) -> Function {
        let first = function.parameters;
        let [held, at, made] = [0, 1, 2].map(|local| Local(first + local));
        let local = Expression::Local;
        let after = |place| Expression::Runtime("sharp_preg_place_after", Type::Int, vec![local(held), place]);
        let add = |by| Expression::Binary(Binary::Add, Type::Int, Box::new(local(at)), Box::new(Expression::Int(by)));
        let number = |place| Expression::Runtime("sharp_preg_number", Type::Int, vec![local(held), place]);
        let (start, more, each, next) = match self.of {
            // No match comes after the last one.
            Of::Matches => (
                after(Expression::Int(-1)),
                (Binary::GreaterOrEqual, Expression::Int(0)),
                Expression::Runtime("sharp_preg_set_of", GROUPS, vec![local(held), self.pattern, self.text, local(at)]),
                after(local(at)),
            ),
            Of::Parts => (
                Expression::Int(0),
                (Binary::Less, Expression::TextLength(Box::new(local(held)))),
                Expression::Runtime(
                    "sharp_text_part",
                    Type::Text,
                    vec![self.text, number(local(at)), number(add(WIDE))],
                ),
                add(WIDE * 2),
            ),
        };
        let turns = Statement::Loop {
            condition: Expression::Binary(more.0, Type::Int, Box::new(local(at)), Box::new(more.1)),
            body: vec![Statement::Append(Place::Local(made), each)],
            step: vec![Statement::Set(at, next)],
            test_first: true,
        };

        Function {
            name: function.name.clone(),
            parameters: first,
            locals: [&function.locals[..first], &[Type::Text, Type::Int, SETS]].concat(),
            returns: Some(SETS),
            asynchronous: false,
            yields: None,
            body: vec![
                Statement::Set(held, Expression::Call(places, (0..first).map(|index| local(Local(index))).collect())),
                Statement::Set(at, start),
                Statement::Set(made, Expression::List(Element::Counted, Vec::new())),
                turns,
                Statement::Return(Some(local(made))),
            ],
        }
    }
}

fn place(child: Child<'_>) {
    match child {
        Child::Expression(expression) => {
            match expression {
                Expression::Runtime(symbol, _, _) if *symbol == MATCH.0 => *symbol = MATCH.1,
                Expression::Runtime(symbol, kind, _) if *symbol == TAKE.0 => (*symbol, *kind) = (TAKE.1, Type::Text),
                Expression::List(_, values) if values.is_empty() => *expression = Expression::Text(Vec::new()),
                Expression::Throw(_, kind) if *kind == SETS => *kind = Type::Text,
                _ => {}
            }
            children(expression, &mut |child| place(child));
        }
        Child::Statement(statement) => parts(statement, &mut |child| place(child)),
        Child::Statements(statements) => {
            for statement in statements {
                parts(statement, &mut |child| place(child));
            }
        }
        Child::Place(_) => {}
    }
}
