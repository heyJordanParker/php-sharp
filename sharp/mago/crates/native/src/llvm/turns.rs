//! Lets go of what a turn of a loop made once the turn reads it no more, as Rust does where the block of it ends.
//!
//! A local keeps its value until it is given another one. For one a loop's body declares, that is in the next turn, when
//! the new value is made: `const lines = await files.readLines(path);` in a loop has the lines of two turns in memory
//! at once, and those of the last turn for as long as the function runs.

use std::collections::BTreeMap;

use mago_hash::HashMap;

use super::borrow::Node;
use super::borrow::each;
use super::borrow::each_in;
use super::borrow::each_named;
use super::borrow::each_statement;
use super::borrow::lent_by;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;

pub(super) fn with_turns(mut program: Program) -> Program {
    if program.classes.iter().any(|class| class.destructs) || program.functions.iter().any(sees_frees) {
        return program;
    }
    for function in &mut program.functions {
        if function.yields.is_some() || !is_plain(function) {
            continue;
        }
        let mut turns = Turns { names: HashMap::default(), lent: Vec::new(), locals: function.locals.clone() };
        each_in(&function.body, &mut |node| {
            each_named(node, &mut |local| *turns.names.entry(local).or_default() += 1);
            if let Node::Expression(Expression::Assign(local, value)) = node {
                turns.lends(*local, value);
            } else if let Node::Statement(Statement::Set(local, value)) = node {
                turns.lends(*local, value);
            }
        });
        turns.statements(&mut function.body);
    }

    program
}

/// Whether the function can tell when a value is freed: through a weak reference to it, or as a program or a database
/// that it is the last to hold ends with it.
fn sees_frees(function: &Function) -> bool {
    let mut sees = false;
    each_in(&function.body, &mut |node| {
        sees |= matches!(node, Node::Expression(Expression::Runtime(symbol, ..))
            if ["sharp_weak", "sharp_process", "sharp_database"].iter().any(|start| symbol.starts_with(start)));
    });

    sees
}

/// Whether each local of the function is named by the code that reads it, and code runs from the start of each block.
fn is_plain(function: &Function) -> bool {
    let mut plain = true;
    each_in(&function.body, &mut |node| {
        plain &= !matches!(
            node,
            Node::Statement(
                Statement::Label(_)
                    | Statement::Goto(_)
                    | Statement::Global(_)
                    | Statement::ForEach { .. }
                    | Statement::Frame(..)
                    | Statement::Reframe(_)
            )
        );
    });

    plain
}

struct Turns {
    /// How many places of the function name each local.
    names: HashMap<Local, usize>,
    /// Each local that is given what others may hold for it, with those.
    lent: Vec<(Local, Vec<Local>)>,
    locals: Vec<Type>,
}

impl Turns {
    fn lends(&mut self, local: Local, value: &Expression) {
        let mut holders = Vec::new();
        lent_by(value, &mut |holder| holders.push(holder));
        if !holders.is_empty() && self.locals[local.0].is_counted() {
            self.lent.push((local, holders));
        }
    }

    fn statements(&self, statements: &mut Vec<Statement>) {
        for statement in statements {
            match statement {
                Statement::If { then, otherwise, .. } => {
                    self.statements(then);
                    self.statements(otherwise);
                }
                Statement::Loop { body, .. } => {
                    self.statements(body);
                    self.turn(body);
                }
                Statement::Try { body, catches, finally } => {
                    self.statements(body);
                    for catch in catches {
                        self.statements(&mut catch.body);
                    }
                    self.statements(finally);
                }
                _ => {}
            }
        }
    }

    /// Ends each local of a loop's body after the last statement of the body that reads what it holds.
    fn turn(&self, body: &mut Vec<Statement>) {
        // The first and the last statement that names each local, and how many places do.
        let mut spans: HashMap<Local, (usize, usize, usize)> = HashMap::default();
        let mut made = Vec::new();
        for (at, statement) in body.iter().enumerate() {
            each_statement(statement, &mut |node| {
                let set = match node {
                    Node::Statement(Statement::Set(local, value)) => Some((*local, value)),
                    Node::Expression(Expression::Assign(local, value)) => Some((*local, value.as_ref())),
                    _ => None,
                };
                if let Some((local, value)) = set
                    && !spans.contains_key(&local)
                    && self.is_made(local, value)
                {
                    made.push((at, local));
                }
                each_named(node, &mut |local| {
                    let span = spans.entry(local).or_insert((at, at, 0));
                    span.1 = at;
                    span.2 += 1;
                });
            });
        }
        let mut ends: BTreeMap<usize, Vec<Local>> = BTreeMap::new();
        for (at, local) in made {
            if let Some(end) = self.end_of(local, at, &spans)
                && !leaves(&body[end])
            {
                ends.entry(end).or_default().push(local);
            }
        }
        for (end, locals) in ends.into_iter().rev() {
            let after = body.split_off(end + 1);
            body.extend(locals.into_iter().map(Statement::End));
            body.extend(after);
        }
    }

    /// Whether the local holds memory that the value makes, rather than what another holder keeps.
    fn is_made(&self, local: Local, value: &Expression) -> bool {
        let mut names_itself = false;
        each(value, &mut |node| each_named(node, &mut |named| names_itself |= named == local));

        !names_itself
            && matches!(self.locals[local.0], Type::Text | Type::List(_) | Type::Table { .. })
            && !is_read(value)
    }

    /// The last statement of a body that reads what the local holds from the statement `at` on, which gives it its value:
    /// itself, or through a local that may name a part of it. None where code outside of these statements reads either.
    fn end_of(&self, local: Local, at: usize, spans: &HashMap<Local, (usize, usize, usize)>) -> Option<usize> {
        let mut named = vec![local];
        let mut next = 0;
        let mut end = at;
        while let Some(&holder) = named.get(next) {
            let (first, last, places) = *spans.get(&holder)?;
            let starts = if holder == local { first == at } else { first >= at };
            if !starts || self.names.get(&holder) != Some(&places) {
                return None;
            }
            end = end.max(last);
            for (other, holders) in &self.lent {
                if holders.contains(&holder) && !named.contains(other) {
                    named.push(*other);
                }
            }
            next += 1;
        }

        Some(end)
    }
}

/// Whether the expression only reads a value that is there.
fn is_read(expression: &Expression) -> bool {
    match expression {
        Expression::At(_, value) | Expression::Then(_, value) => is_read(value),
        Expression::Local(_)
        | Expression::Field(..)
        | Expression::Index(..)
        | Expression::Held(..)
        | Expression::EntryKey(..)
        | Expression::EntryValue(..)
        | Expression::Lookup(..)
        | Expression::Text(_)
        | Expression::Case(..)
        | Expression::Null(_)
        | Expression::Fixed(..) => true,
        _ => false,
    }
}

/// Whether no code after the statement runs.
pub(super) fn leaves(statement: &Statement) -> bool {
    matches!(statement, Statement::Return(_) | Statement::Throw(_) | Statement::Break(_) | Statement::Continue(_))
}
