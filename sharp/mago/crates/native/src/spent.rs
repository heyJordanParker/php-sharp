//! Takes each element out of a list that only one loop reads, so its memory is free for what the next turns make.
//!
//! `for (const line of this.lines())` holds every line until the loop ends, beside all the loop makes of them. Nothing
//! reads the list after the loop, so each turn takes its line, which goes as the turn ends.

use crate::mir::Binary;
use crate::mir::Expression;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::take::bare;
use crate::take::bare_mut;
use crate::walk::Node;
use crate::walk::blocks;
use crate::walk::each_in;

pub(crate) fn spend(program: &mut Program) {
    // A destructor would run in a turn, and not after the loop.
    if program.classes.iter().any(|class| class.destructs) {
        return;
    }
    for function in &mut program.functions {
        let mut uses = Uses { reads: vec![0; function.locals.len()], writes: vec![0; function.locals.len()] };
        each_in(&function.body, &mut |node| uses.node(node));
        block(&mut function.body, &mut uses, function.parameters, &function.locals);
    }
}

/// How often the code reads each local, and how often it writes it.
struct Uses {
    reads: Vec<usize>,
    writes: Vec<usize>,
}

impl Uses {
    /// Whether no code but the statements names the local.
    fn are_all_in(&self, local: Local, statements: &[Statement]) -> bool {
        let mut found = Self { reads: vec![0; self.reads.len()], writes: vec![0; self.writes.len()] };
        each_in(statements, &mut |node| found.node(node));

        (found.reads[local.0], found.writes[local.0]) == (self.reads[local.0], self.writes[local.0])
    }

    fn node(&mut self, node: Node<'_>) {
        if let Some(mut place) = node.changes() {
            while let Place::Element(outer, _) = place {
                place = outer;
            }
            if let Place::Local(local) = place {
                self.writes[local.0] += 1;
            }
        }
        match node {
            Node::Expression(Expression::Local(local)) => self.reads[local.0] += 1,
            Node::Expression(
                Expression::Assign(local, _)
                | Expression::Replace(local, _)
                | Expression::Address(local)
                | Expression::Current(local, _),
            )
            | Node::Statement(Statement::Set(local, _)) => self.writes[local.0] += 1,
            _ => {}
        }
    }
}

fn block(statements: &mut Vec<Statement>, uses: &mut Uses, parameters: usize, locals: &[Type]) {
    hand_on(statements, uses, parameters, locals);
    leave_missing(statements, uses, locals);
    for at in 0..statements.len() {
        blocks(&mut statements[at], &mut |statements| block(statements, uses, parameters, locals));
        let (before, after) = statements.split_at_mut(at);
        let Some(Statement::Loop { condition, body, step, test_first: true }) = after.first_mut() else {
            continue;
        };
        let Some((index, list)) = counted(condition) else {
            continue;
        };
        // Its count and the element are what reads it, and each index comes once.
        let is_read_once = uses.reads[list.0] == 2;
        if !is_read_once || uses.writes[index.0] != 2 || !is_next(step, index) || !is_made(before, list, uses) {
            continue;
        }
        for statement in body {
            if let Statement::Set(_, value) = statement
                && let Expression::Index(from, turn, of) = bare(value)
                && *bare(from) == Expression::Local(list)
                && *bare(turn) == Expression::Local(index)
                && matches!(of, Type::Text | Type::Object | Type::List(_) | Type::Table { .. })
            {
                let turn = Box::new(Expression::Local(index));
                *value = Expression::Take(Box::new(Place::Local(list)), turn, None, *of);
            }
        }
    }
}

/// Has the local that a list ends up in take it at once, where another only holds it until then. A method that waits runs
/// its `finally` once it is let go of, so the local of an object holds it as long as it is there.
fn hand_on(statements: &mut Vec<Statement>, uses: &Uses, parameters: usize, locals: &[Type]) {
    let mut at = 0;
    while at < statements.len() {
        if let Statement::Set(to, value) = &statements[at]
            && let Expression::Local(from) = *bare(value)
            && from.0 >= parameters
            && locals[from.0] == locals[to.0]
            && matches!(locals[from.0], Type::Text | Type::List(_) | Type::Table { .. })
            && (uses.reads[from.0], uses.writes[from.0]) == (1, 1)
            && let to = *to
            && uses.are_all_in(to, &statements[at..])
            && let Some(Statement::Set(held, _)) =
                statements[..at].iter_mut().find(|one| matches!(one, Statement::Set(set, _) if *set == from))
        {
            *held = to;
            statements.remove(at);
        } else {
            at += 1;
        }
    }
}

/// Sets a list that has another in its place where it is missing, as `made() ?? []`, with no second local that holds it.
fn leave_missing(statements: &mut Vec<Statement>, uses: &mut Uses, locals: &[Type]) {
    let mut at = 0;
    while at < statements.len() {
        if let Statement::Set(list, value) = &mut statements[at]
            && matches!(locals[list.0], Type::List(_))
            && uses.writes[list.0] == 1
            && let Expression::Conditional(missing, other, held) = bare_mut(value)
            && let Expression::IsNull(assigned) = bare_mut(missing)
            && let Expression::Assign(first, made) = bare_mut(assigned)
            && *bare(held) == Expression::Local(*first)
            && locals[first.0] == locals[list.0]
            && uses.reads[first.0] == 1
            && uses.writes[first.0] == 1
        {
            let (list, made) = (*list, std::mem::replace(made.as_mut(), Expression::Int(0)));
            let other = std::mem::replace(other.as_mut(), Expression::Int(0));
            uses.reads[first.0] = 0;
            uses.writes[first.0] = 0;
            uses.writes[list.0] = 2;
            let missing = Statement::If {
                condition: Expression::IsNull(Box::new(Expression::Local(list))),
                then: vec![Statement::Set(list, other)],
                otherwise: Vec::new(),
            };
            statements.splice(at..=at, [Statement::Set(list, made), missing]);
            at += 1;
        }
        at += 1;
    }
}

/// The index and the list of a loop over a whole list.
fn counted(condition: &Expression) -> Option<(Local, Local)> {
    let Expression::Binary(Binary::Less, Type::Int, index, count) = bare(condition) else {
        return None;
    };
    let (Expression::Local(index), Expression::Count(list)) = (bare(index), bare(count)) else {
        return None;
    };
    let Expression::Local(list) = bare(list) else {
        return None;
    };

    Some((*index, *list))
}

/// Whether the step of the loop goes on to the next index.
fn is_next(step: &[Statement], index: Local) -> bool {
    let [Statement::Evaluate(step)] = step else {
        return false;
    };
    let Expression::Assign(to, sum) = bare(step) else {
        return false;
    };
    let Expression::Binary(Binary::Add, Type::Int, one, other) = bare(sum) else {
        return false;
    };

    *to == index && *bare(one) == Expression::Local(index) && *bare(other) == Expression::Int(1)
}

/// Whether the statements before the loop give the local a list that a call made, or one that is new in its place.
fn is_made(before: &[Statement], list: Local, uses: &Uses) -> bool {
    let is_call = |value: &Expression| matches!(bare(value), Expression::Call(..) | Expression::Runtime(..));
    let Some(set) = before.iter().rposition(|one| matches!(one, Statement::Set(local, _) if *local == list)) else {
        return false;
    };
    let Statement::Set(_, value) = &before[set] else {
        return false;
    };
    let is_new = match before.get(set + 1) {
        Some(Statement::If { condition: Expression::IsNull(missing), then, .. })
            if **missing == Expression::Local(list) =>
        {
            matches!(then.as_slice(), [Statement::Set(_, Expression::List(..))])
        }
        _ => false,
    };

    is_call(value) && uses.writes[list.0] == 1 + usize::from(is_new)
}
