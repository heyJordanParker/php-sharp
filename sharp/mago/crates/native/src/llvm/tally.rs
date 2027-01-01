//! How often a function runs each statement that steps a number, at most.
//!
//! `found++` in a loop over a list runs once for each element, and a list has fewer elements than an `int` has room for.
//! So where every loop around a step ends after a number of turns that the code shows, all its steps together stay
//! below a number too, and need no check.

use super::borrow::Node;
use super::borrow::each;
use super::borrow::each_in;
use super::borrow::each_statement;
use super::borrow::each_written;
use super::borrow::without_site;
use super::spans::Span;
use crate::mir::Binary;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Statement;
use crate::mir::Type;

/// More turns than it is worth telling apart from no end.
const MOST: i128 = 1 << 62;
/// The turns in which a number of 64 bits loses each of them, and the last time the loop asks.
const BITS: i128 = 65;

/// The steps of a function's numbers.
pub(super) struct Steps<'program> {
    steps: Vec<Step<'program>>,
    loops: Vec<Option<Turns<'program>>>,
}

/// One statement that adds to a local, or takes from it.
pub(super) struct Step<'program> {
    local: Local,
    pub by: &'program Expression,
    pub is_down: bool,
    /// The loops around it, or none where it stands in code that an expression holds.
    loops: Option<Vec<usize>>,
}

/// What ends a loop.
enum Turns<'program> {
    /// The local goes up in each turn, and stays below the number.
    Up(Local, &'program Expression),
    /// The local goes down in each turn, and stays above the number.
    Down(Local, &'program Expression),
    /// A number loses a bit in each turn, until it is 0.
    Bits,
}

impl<'program> Steps<'program> {
    pub(super) fn of(function: &'program Function) -> Self {
        let mut found = Self { steps: Vec::new(), loops: Vec::new() };
        found.walk(&function.body, &mut Vec::new());

        found
    }

    pub(super) fn of_local(&self, local: Local) -> impl Iterator<Item = &Step<'program>> {
        self.steps.iter().filter(move |step| step.local == local)
    }

    /// How often the function runs the step at most, where `span` says between which numbers an expression is.
    pub(super) fn times(&self, step: &Step<'_>, span: &dyn Fn(&Expression) -> Option<Span>) -> Option<i128> {
        step.loops.as_ref()?.iter().try_fold(1i128, |times, turned| {
            let (from, to) = match self.loops[*turned].as_ref()? {
                Turns::Up(local, end) => (span(&Expression::Local(*local)), span(end)),
                Turns::Down(local, end) => (span(end), span(&Expression::Local(*local))),
                Turns::Bits => return Some(times * BITS).filter(|times| *times < MOST),
            };
            // A loop that no number reaches yet has no turn, and one that ends at its end asks once more.
            let turns = from.zip(to).map_or(0, |(from, to)| (to.high - from.low).max(0) + 2);

            times.checked_mul(turns).filter(|times| *times < MOST)
        })
    }

    fn walk(&mut self, statements: &'program [Statement], around: &mut Vec<usize>) {
        for statement in statements {
            match statement {
                Statement::If { condition, then, otherwise } => {
                    each(condition, &mut |node| self.adds(node, Some(around)));
                    self.walk(then, around);
                    self.walk(otherwise, around);
                }
                Statement::Loop { condition, body, step, .. } => {
                    around.push(self.loops.len());
                    self.loops.push(turns(condition, body, step));
                    each(condition, &mut |node| self.adds(node, Some(around)));
                    self.walk(body, around);
                    self.walk(step, around);
                    around.pop();
                }
                Statement::Try { body, catches, finally } => {
                    self.walk(body, around);
                    for catch in catches {
                        self.walk(&catch.body, around);
                    }
                    self.walk(finally, around);
                }
                statement => {
                    let mut holds = false;
                    each_statement(statement, &mut |node| {
                        holds |= matches!(node, Node::Statement(Statement::Loop { .. } | Statement::ForEach { .. }));
                    });
                    each_statement(statement, &mut |node| self.adds(node, (!holds).then_some(around)));
                }
            }
        }
    }

    fn adds(&mut self, node: Node<'program>, around: Option<&Vec<usize>>) {
        let (local, value) = match node {
            Node::Expression(Expression::Assign(local, value) | Expression::Replace(local, value)) => {
                (*local, value.as_ref())
            }
            Node::Statement(Statement::Set(local, value)) => (*local, value),
            _ => return,
        };
        if let Some((by, is_down)) = step(local, value) {
            self.steps.push(Step { local, by, is_down, loops: around.cloned() });
        }
    }
}

/// What the value adds to the local's own, and whether it takes that from it instead. None for any other value.
pub(super) fn step(local: Local, value: &Expression) -> Option<(&Expression, bool)> {
    let own = |side: &Expression| *without_site(side) == Expression::Local(local);
    match without_site(value) {
        Expression::Binary(Binary::Add, Type::Int, one, by) if own(one) => Some((by, false)),
        Expression::Binary(Binary::Add, Type::Int, by, one) if own(one) => Some((by, false)),
        Expression::Binary(Binary::Subtract, Type::Int, one, by) if own(one) => Some((by, true)),
        _ => None,
    }
}

/// What ends the loop, where each turn brings that nearer.
fn turns<'program>(
    condition: &'program Expression,
    body: &'program [Statement],
    step: &'program [Statement],
) -> Option<Turns<'program>> {
    if let Expression::And(one, two) = without_site(condition) {
        return turns(one, body, step).or_else(|| turns(two, body, step));
    }
    let Expression::Binary(operator, Type::Int, left, right) = without_site(condition) else {
        return None;
    };
    let (mut writes, mut goes_on) = (Vec::new(), false);
    let mut looks = |node: Node<'program>| {
        each_written(node, &mut |local| writes.push((local, written(node))));
        goes_on |= matches!(node, Node::Statement(Statement::Continue(_)));
    };
    each(condition, &mut looks);
    each_in(body, &mut looks);
    each_in(step, &mut looks);
    // Every turn runs the step, and each statement of the body that stands in no other one, unless it goes on before.
    let always = |local: Local| {
        let sets = |statement: &Statement| {
            let mut sets = false;
            if !matches!(statement, Statement::If { .. } | Statement::Loop { .. } | Statement::Try { .. }) {
                let node = Node::Statement(statement);
                each_written(node, &mut |held| sets |= held == local);
                if let Statement::Evaluate(value) = statement {
                    each_written(Node::Expression(without_site(value)), &mut |held| sets |= held == local);
                }
            }

            sets
        };

        step.iter().any(sets) || !goes_on && body.iter().any(sets)
    };
    // Whether each write of the local is one that `brings` it nearer.
    let all = |side: &'program Expression, brings: &dyn Fn(Local, &Expression) -> bool| {
        let Expression::Local(local) = *without_site(side) else {
            return None;
        };
        let mut own = writes.iter().filter(|(held, _)| *held == local).peekable();

        (own.peek().is_some() && own.all(|(_, value)| value.is_some_and(|value| brings(local, value))) && always(local))
            .then_some(local)
    };
    let goes = |down: bool| {
        move |local: Local, value: &Expression| {
            step_of(local, value).is_some_and(|by| if down { by < 0 } else { by > 0 })
        }
    };
    let is_zero = |side: &Expression| *without_site(side) == Expression::Int(0);
    let (low, high) = match operator {
        Binary::Less | Binary::LessOrEqual => (left, right),
        Binary::Greater | Binary::GreaterOrEqual => (right, left),
        Binary::NotEqual if is_zero(right) => return all(left, &loses_a_bit).map(|_| Turns::Bits),
        _ => return None,
    };
    if let Some(local) = all(low, &goes(false)) {
        return Some(Turns::Up(local, high));
    }
    if let Some(local) = all(high, &goes(true)) {
        return Some(Turns::Down(local, low));
    }

    (is_zero(low) && *operator != Binary::LessOrEqual && *operator != Binary::GreaterOrEqual)
        .then(|| all(high, &loses_a_bit))
        .flatten()
        .map(|_| Turns::Bits)
}

fn written(node: Node<'_>) -> Option<&Expression> {
    match node {
        Node::Expression(Expression::Assign(_, value) | Expression::Replace(_, value)) => Some(value),
        Node::Statement(Statement::Set(_, value)) => Some(value),
        _ => None,
    }
}

/// The number the source writes that the value adds to the local's own.
fn step_of(local: Local, value: &Expression) -> Option<i64> {
    let (by, is_down) = step(local, value)?;
    let Expression::Int(by) = *without_site(by) else {
        return None;
    };

    if is_down { by.checked_neg() } else { Some(by) }
}

/// Whether the value is the local's own with at least one bit less: a part of it, or it without its lowest one.
fn loses_a_bit(local: Local, value: &Expression) -> bool {
    let own = |side: &Expression| *without_site(side) == Expression::Local(local);
    let without_lowest = |side: &Expression| step_of(local, without_site(side)) == Some(-1);
    match without_site(value) {
        Expression::Binary(Binary::Divide, Type::Int, one, by) => {
            own(one) && matches!(without_site(by), Expression::Int(2..))
        }
        Expression::Binary(Binary::BitwiseAnd, Type::Int, one, two) => {
            own(one) && without_lowest(two) || without_lowest(one) && own(two)
        }
        _ => false,
    }
}
