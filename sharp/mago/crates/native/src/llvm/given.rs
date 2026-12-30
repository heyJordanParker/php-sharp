//! Gives a function that is told `true` or `false` by its caller a copy of its own for each.
//!
//! `name.compareTo(other)` asks a function that also compares without regard to case, and a parameter says which. In
//! the copy for `false` only the plain way is left, and a function that then only gives one of its parameters back is
//! not called at all, so no code counts a holder of the text on the way. Nor is one that then only asks sharp/runtime
//! whether a text holds another.

use mago_hash::HashMap;

use super::borrow::each_in;
use super::borrow::each_written;
use super::borrow::is_quiet;
use super::borrow::without_site;
use super::fused::in_blocks;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::mir::Unary;
use crate::walk;
use crate::walk::Change;

pub(super) fn with_given(mut program: Program) -> Program {
    let mut copies = HashMap::default();
    let mut at = 0;
    // A copy may call others with what it is given.
    while at < program.functions.len() {
        let mut body = program.functions[at].body.clone();
        walk::statements(&mut body, &mut Calls { functions: &mut program.functions, copies: &mut copies });
        program.functions[at].body = body;
        at += 1;
    }

    program
}

/// What sharp/runtime answers about two texts, which the code that asks may answer where it stands.
const ASKS: [&str; 3] = ["sharp_str_starts_with", "sharp_str_ends_with", "sharp_str_contains"];

/// What a call gives each parameter that the source writes as `true` or `false`.
type Known = Vec<Option<bool>>;

struct Calls<'program> {
    functions: &'program mut Vec<Function>,
    copies: &'program mut HashMap<(usize, Known), FunctionId>,
}

impl Calls<'_> {
    fn copy(&mut self, called: FunctionId, mut known: Known) -> FunctionId {
        let function = &self.functions[called.0];
        if function.asynchronous || function.yields.is_some() {
            return called;
        }
        each_in(&function.body, &mut |node| {
            each_written(node, &mut |local| {
                if let Some(known) = known.get_mut(local.0) {
                    *known = None;
                }
            });
        });
        if known.iter().all(Option::is_none) {
            return called;
        }
        if let Some(copy) = self.copies.get(&(called.0, known.clone())) {
            return *copy;
        }
        let mut copy = function.clone();
        walk::statements(&mut copy.body, &mut Told(&known));
        in_blocks(&mut copy.body, &mut |statements| {
            for statement in std::mem::take(statements) {
                match statement {
                    Statement::If { condition, then, otherwise } => match told(&condition) {
                        Some(true) => statements.extend(then),
                        Some(false) => statements.extend(otherwise),
                        None => statements.push(Statement::If { condition, then, otherwise }),
                    },
                    statement => statements.push(statement),
                }
            }
        });
        self.functions.push(copy);
        let copy = FunctionId(self.functions.len() - 1);
        self.copies.insert((called.0, known), copy);

        copy
    }

    /// The function of sharp/runtime that the function gives all but the last of its parameters, and nothing else.
    fn asks(&self, called: FunctionId) -> Option<(&'static str, Type, usize)> {
        let mut statements =
            self.functions[called.0].body.iter().filter(|statement| !matches!(statement, Statement::Line(_)));
        let (Some(Statement::Return(Some(value))), None) = (statements.next(), statements.next()) else {
            return None;
        };
        let Expression::Runtime(symbol, kind, values) = without_site(value) else {
            return None;
        };
        let passes = values.iter().enumerate().all(|(at, value)| *without_site(value) == Expression::Local(Local(at)));

        (ASKS.contains(symbol) && passes).then_some((*symbol, *kind, values.len()))
    }

    /// The parameter that is all the function gives back.
    fn gives(&self, called: FunctionId) -> Option<usize> {
        let function = &self.functions[called.0];
        let mut statements = function.body.iter().filter(|statement| !matches!(statement, Statement::Line(_)));
        let Some(Statement::Return(Some(value))) = statements.next() else {
            return None;
        };
        let Expression::Local(local) = without_site(value) else {
            return None;
        };
        let is_same = function.returns == function.locals.get(local.0).copied();

        (local.0 < function.parameters && is_same && !function.asynchronous && function.yields.is_none())
            .then_some(local.0)
    }
}

impl Change for Calls<'_> {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        let Expression::Call(called, given) = found else {
            return false;
        };
        for value in given.iter_mut() {
            walk::expression(value, self);
        }
        let known: Known = given.iter().map(told).collect();
        if known.iter().any(Option::is_some) {
            *called = self.copy(*called, known);
        }
        if let Some(place) = self.gives(*called)
            && given.iter().enumerate().all(|(at, value)| at == place || is_quiet(value))
        {
            *found = given.swap_remove(place);
        } else if let Some((symbol, kind, count)) = self.asks(*called)
            && given.iter().skip(count).all(is_quiet)
        {
            given.truncate(count);
            *found = Expression::Runtime(symbol, kind, std::mem::take(given));
        }

        true
    }
}

/// Which of `true` and `false` the source writes as the expression.
fn told(expression: &Expression) -> Option<bool> {
    match without_site(expression) {
        Expression::Bool(value) => Some(*value),
        _ => None,
    }
}

/// Puts what is known of each parameter in its place, and leaves out what that says does not run.
struct Told<'known>(&'known Known);

impl Change for Told<'_> {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        let known = match found {
            Expression::Local(Local(at)) => match self.0.get(*at) {
                Some(Some(value)) => Expression::Bool(*value),
                _ => return false,
            },
            Expression::Unary(Unary::Not, value) => {
                walk::expression(value, self);
                match told(value) {
                    Some(value) => Expression::Bool(!value),
                    None => return true,
                }
            }
            Expression::Conditional(condition, then, otherwise) => {
                walk::expression(condition, self);
                walk::expression(then, self);
                walk::expression(otherwise, self);
                let runs = match told(condition) {
                    Some(true) => then,
                    Some(false) => otherwise,
                    None => return true,
                };

                std::mem::replace(runs.as_mut(), Expression::Null(Type::Bool))
            }
            _ => return false,
        };
        *found = known;

        true
    }
}
