//! Asks a function for its value alone, where the code that calls it drops why it has none.
//!
//! `Int.parse(word).ok()` tells a number from any other word, and a word that is none had a `ParseError` with its
//! message made for it, which nobody read. So `ok()` of a call goes to a copy of the function called, which gives the
//! value or null. The copy makes no error, where making one does nothing else.

use mago_hash::HashMap;

use crate::mir::Binary;
use crate::mir::Class;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::mir::Unary;
use crate::take::bare;
use crate::walk::Child;
use crate::walk::Node;
use crate::walk::children;
use crate::walk::each_child;
use crate::walk::each_in;
use crate::walk::parts;

const OK: &[u8] = b"Result::ok";
const HELD: &[u8] = b"Sharp.Result.Ok::__construct";
const REFUSED: &[u8] = b"Sharp.Result.Err::__construct";
const CONSTRUCTS: &[u8] = b"::__construct";

/// The runtime's functions that an error's message asks, which only give a value.
const QUIET: [&str; 4] = ["sharp_float_is_written", "sharp_int_digits", "sharp_int_read", "sharp_trim_text"];

/// What an `ok()` gives.
#[derive(Debug, Clone, Copy)]
struct Answer {
    kind: Type,
    /// Whether the value becomes another that may be null.
    wraps: bool,
}

struct Answers {
    classes: Vec<Class>,
    functions: Vec<Function>,
    /// What each function gives that is an `ok()`.
    oks: HashMap<usize, Answer>,
    /// The copy of each function for each `ok()`, where it has one.
    copies: HashMap<(usize, usize), Option<usize>>,
    /// Whether nobody can tell that a function did not run, where its value is dropped.
    quiet: HashMap<usize, bool>,
}

pub(crate) fn ask(program: &mut Program) {
    let oks: HashMap<usize, Answer> = program.functions.iter().enumerate().filter_map(answer).collect();
    if oks.is_empty() {
        return;
    }
    let mut asks = Answers {
        classes: std::mem::take(&mut program.classes),
        functions: std::mem::take(&mut program.functions),
        oks,
        copies: HashMap::default(),
        quiet: HashMap::default(),
    };
    let mut at = 0;
    while at < asks.functions.len() {
        let mut body = std::mem::take(&mut asks.functions[at].body);
        for statement in &mut body {
            parts(statement, &mut |child| asks.child(child));
        }
        asks.functions[at].body = body;
        at += 1;
    }
    program.classes = asks.classes;
    program.functions = asks.functions;
}

fn answer((at, function): (usize, &Function)) -> Option<(usize, Answer)> {
    if function.name != OK || function.parameters != 1 {
        return None;
    }
    let mut wraps = false;
    each_in(&function.body, &mut |node| wraps |= matches!(node, Node::Expression(Expression::Some(_))));

    Some((at, Answer { kind: function.returns?, wraps }))
}

impl Answers {
    fn child(&mut self, child: Child<'_>) {
        each_child(child, &mut |expression| {
            children(expression, &mut |child| self.child(child));
            let Expression::Call(ok, results) = expression else {
                return;
            };
            let [result] = results.as_mut_slice() else {
                return;
            };
            let Expression::Call(function, arguments) = crate::take::bare_mut(result) else {
                return;
            };
            if let Some(copy) = self.copy(function.0, ok.0) {
                *expression = Expression::Call(FunctionId(copy), std::mem::take(arguments));
            }
        });
    }

    /// The function that gives what the `ok()` gives of the result of this one.
    fn copy(&mut self, function: usize, ok: usize) -> Option<usize> {
        let answer = *self.oks.get(&ok)?;
        if let Some(copy) = self.copies.get(&(function, ok)) {
            return *copy;
        }
        // A function that calls itself has no copy while it is made.
        self.copies.insert((function, ok), None);
        let held = &self.functions[function];
        if held.asynchronous || held.yields.is_some() || held.body.is_empty() {
            return None;
        }
        let mut copy = Function { returns: Some(answer.kind), ..held.clone() };
        for statement in &mut copy.body {
            self.returns(statement, answer, ok)?;
        }
        self.functions.push(copy);
        let at = self.functions.len() - 1;
        self.copies.insert((function, ok), Some(at));

        Some(at)
    }

    /// Has each `return` of the statement give the answer, or gives none where one can't.
    fn returns(&mut self, statement: &mut Statement, answer: Answer, ok: usize) -> Option<()> {
        if let Statement::Return(result) = statement {
            let given = self.given(result.as_ref()?, answer, ok)?;
            *result = Some(given);

            return Some(());
        }
        let mut gives = Some(());
        parts(statement, &mut |child| match child {
            Child::Statement(statement) => gives = gives.and_then(|()| self.returns(statement, answer, ok)),
            Child::Statements(statements) => {
                for statement in statements {
                    gives = gives.and_then(|()| self.returns(statement, answer, ok));
                }
            }
            child => each_child(child, &mut |expression| {
                let mut leaves = false;
                crate::walk::each(expression, &mut |node| {
                    leaves |= matches!(node, Node::Statement(Statement::Return(_)));
                });
                if leaves {
                    gives = None;
                }
            }),
        });

        gives
    }

    fn given(&mut self, result: &Expression, answer: Answer, ok: usize) -> Option<Expression> {
        Some(match result {
            Expression::At(site, result) => Expression::At(site.clone(), Box::new(self.given(result, answer, ok)?)),
            Expression::New(_, constructor, values) => {
                let [value] = values.as_slice() else {
                    return None;
                };
                let name = self.functions[constructor.0].name.as_slice();
                let (holds, refuses) = (name == HELD, name == REFUSED);
                if holds && answer.wraps {
                    Expression::Some(Box::new(value.clone()))
                } else if holds {
                    value.clone()
                } else if refuses && self.is_quiet(value, false) {
                    Expression::Null(answer.kind)
                } else {
                    return None;
                }
            }
            Expression::Conditional(asks, one, other) => {
                let [one, other] = [self.given(one, answer, ok)?, self.given(other, answer, ok)?].map(Box::new);

                Expression::Conditional(asks.clone(), one, other)
            }
            Expression::Call(function, arguments) => {
                Expression::Call(FunctionId(self.copy(function.0, ok)?), arguments.clone())
            }
            _ => return None,
        })
    }

    /// Whether nobody can tell that the code did not run, where its value is dropped. A constructor writes its own new
    /// object.
    fn is_quiet(&mut self, value: &Expression, constructs: bool) -> bool {
        let mut all = |values: &mut dyn Iterator<Item = &Expression>| {
            for value in values {
                if !self.is_quiet(value, constructs) {
                    return false;
                }
            }

            true
        };
        match value {
            Expression::Int(_)
            | Expression::Float(_)
            | Expression::Bool(_)
            | Expression::Text(_)
            | Expression::Local(_)
            | Expression::Null(_) => true,
            Expression::At(_, value)
            | Expression::IntToText(value)
            | Expression::Some(value)
            | Expression::Unwrap(value)
            | Expression::IsNull(value)
            | Expression::TextLength(value)
            | Expression::Assign(_, value)
            | Expression::Field(value, ..)
            | Expression::Unary(Unary::Not, value) => self.is_quiet(value, constructs),
            Expression::Join(values) | Expression::List(_, values) => all(&mut values.iter()),
            Expression::And(one, other) | Expression::Or(one, other) | Expression::Then(one, other) => {
                all(&mut [&**one, other].into_iter())
            }
            Expression::Conditional(asks, one, other) => all(&mut [&**asks, one, other].into_iter()),
            Expression::Binary(operator, _, one, other) => compares(*operator) && all(&mut [&**one, other].into_iter()),
            Expression::Table { entries, .. } => {
                all(&mut entries.iter().flat_map(|(key, value)| std::iter::once(key).chain(value)))
            }
            Expression::SetField(object, _, _, value) => {
                constructs && *bare(object) == Expression::Local(Local(0)) && self.is_quiet(value, constructs)
            }
            Expression::Runtime(symbol, _, values) => QUIET.contains(symbol) && all(&mut values.iter()),
            Expression::New(class, function, values) => {
                let own = self.classes[class.0].destructs;

                !own && values.iter().all(|value| self.is_quiet(value, constructs)) && self.runs_quietly(function.0)
            }
            Expression::Call(function, values) => {
                values.iter().all(|value| self.is_quiet(value, constructs)) && self.runs_quietly(function.0)
            }
            _ => false,
        }
    }

    fn runs_quietly(&mut self, function: usize) -> bool {
        if let Some(quiet) = self.quiet.get(&function) {
            return *quiet;
        }
        // A function that calls itself may not end.
        self.quiet.insert(function, false);
        let held = &self.functions[function];
        if held.asynchronous || held.yields.is_some() {
            return false;
        }
        let (body, constructs) = (held.body.clone(), held.name.ends_with(CONSTRUCTS));
        let quiet = body.iter().all(|statement| self.does_nothing(statement, constructs));
        self.quiet.insert(function, quiet);

        quiet
    }

    fn does_nothing(&mut self, statement: &Statement, constructs: bool) -> bool {
        match statement {
            Statement::Set(_, value) | Statement::Evaluate(value) | Statement::Return(Some(value)) => {
                self.is_quiet(value, constructs)
            }
            Statement::If { condition, then, otherwise } => {
                self.is_quiet(condition, constructs)
                    && then.iter().chain(otherwise).all(|statement| self.does_nothing(statement, constructs))
            }
            Statement::Return(None) | Statement::Line(_) | Statement::Inline(_) => true,
            _ => false,
        }
    }
}

/// Whether the operator only compares, and throws nothing.
fn compares(operator: Binary) -> bool {
    matches!(
        operator,
        Binary::Equal
            | Binary::NotEqual
            | Binary::Less
            | Binary::LessOrEqual
            | Binary::Greater
            | Binary::GreaterOrEqual
            | Binary::Compare
    )
}
