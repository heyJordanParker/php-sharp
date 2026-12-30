//! Asks a text for its length once, ahead of a loop that runs while a place is below it.
//!
//! `for (let at = 0; at < text.length(); at++) { … }` asks in every turn. The length is one of characters, so a call
//! gives it, where that of a Rust `str` is one of bytes that lies beside its pointer. No turn changes the text of a local
//! that the loop does not write, or of a field that only constructors do.

use super::borrow;
use super::borrow::Node;
use super::borrow::Written;
use super::borrow::each;
use super::borrow::each_in;
use super::borrow::each_written;
use super::borrow::without_site;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk;
use crate::walk::Change;

pub(super) fn with_lengths(mut program: Program) -> Program {
    let asks: Vec<bool> = program.functions.iter().map(is_length).collect();
    if !asks.contains(&true) {
        return program;
    }
    let constructors = borrow::constructors(&program);
    let written = borrow::written(&program, &constructors);
    let Some(written) = written.last() else {
        return program;
    };
    for (id, function) in program.functions.iter_mut().enumerate() {
        let mut body = std::mem::take(&mut function.body);
        let lengths = Lengths { asks: &asks, written, constructs: constructors.contains(&id) };
        lengths.statements(&mut body, &mut function.locals);
        function.body = body;
    }

    program
}

/// Whether the function only gives the length of the text it takes.
fn is_length(function: &Function) -> bool {
    let [Statement::Return(Some(value))] = function.body.as_slice() else {
        return false;
    };

    matches!(without_site(value), Expression::Runtime("sharp_mb_strlen", _, given)
        if matches!(given.as_slice(), [text, encoding]
            if *without_site(text) == Expression::Local(Local(0))
                && matches!(without_site(encoding), Expression::Text(_))))
}

struct Lengths<'program> {
    /// Which functions give the length of a text.
    asks: &'program [bool],
    /// The fields that any code can write, after their object is made.
    written: &'program Written,
    /// Whether the function writes the fields of a new object.
    constructs: bool,
}

impl Lengths<'_> {
    fn statements(&self, list: &mut Vec<Statement>, locals: &mut Vec<Type>) {
        for mut statement in std::mem::take(list) {
            match &mut statement {
                Statement::If { then, otherwise, .. } => {
                    self.statements(then, locals);
                    self.statements(otherwise, locals);
                }
                Statement::Try { body, catches, finally } => {
                    self.statements(body, locals);
                    for catch in catches {
                        self.statements(&mut catch.body, locals);
                    }
                    self.statements(finally, locals);
                }
                Statement::ForEach { body, .. } => self.statements(body, locals),
                Statement::Loop { condition, body, step, test_first: true } => {
                    for asked in self.asked(condition, body, step) {
                        locals.push(Type::Int);
                        let length = Local(locals.len() - 1);
                        let mut known = Known { asked: &asked, length };
                        walk::expression(condition, &mut known);
                        walk::statements(body, &mut known);
                        walk::statements(step, &mut known);
                        list.push(Statement::Set(length, asked));
                    }
                    self.statements(body, locals);
                }
                Statement::Loop { body, .. } => self.statements(body, locals),
                _ => {}
            }
            list.push(statement);
        }
    }

    /// The calls in the condition of a loop that give the length of a text no turn changes.
    fn asked(&self, condition: &Expression, body: &[Statement], step: &[Statement]) -> Vec<Expression> {
        let mut found = Vec::new();
        self.first_asked(condition, &mut found);
        if found.is_empty() {
            return found;
        }
        let mut changed = Vec::new();
        each(condition, &mut |node| each_written(node, &mut |local| changed.push(local)));
        for statements in [body, step] {
            each_in(statements, &mut |node| each_written(node, &mut |local| changed.push(local)));
        }
        found.retain(|call| {
            let mut stays = true;
            each(call, &mut |node| {
                stays &= !matches!(node, Node::Expression(Expression::Local(local)) if changed.contains(local));
            });

            stays
        });

        found
    }

    /// Adds each such call that working the condition out always runs. Another may ask what is null.
    fn first_asked(&self, condition: &Expression, found: &mut Vec<Expression>) {
        match condition {
            Expression::At(_, value) | Expression::Unary(_, value) => self.first_asked(value, found),
            Expression::And(one, _) | Expression::Or(one, _) => self.first_asked(one, found),
            Expression::Binary(_, _, one, two) => {
                self.first_asked(one, found);
                self.first_asked(two, found);
            }
            Expression::Call(function, given)
                if self.asks.get(function.0) == Some(&true)
                    && matches!(given.as_slice(), [text] if self.is_steady(without_site(text)))
                    && !found.contains(condition) =>
            {
                found.push(condition.clone());
            }
            _ => {}
        }
    }

    /// Whether the text changes only as a local it is read through does.
    fn is_steady(&self, text: &Expression) -> bool {
        match text {
            Expression::Local(_) => true,
            Expression::Field(object, class, index) => {
                !self.constructs
                    && !self.written.contains(&(class.0, *index))
                    && matches!(without_site(object), Expression::Local(_))
            }
            _ => false,
        }
    }
}

/// Reads the length from the local that holds it.
struct Known<'call> {
    asked: &'call Expression,
    length: Local,
}

impl Change for Known<'_> {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        let is_asked = found == self.asked;
        if is_asked {
            *found = Expression::Local(self.length);
        }

        is_asked
    }
}
