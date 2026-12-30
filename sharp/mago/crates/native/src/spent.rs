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
        block(&mut function.body, &uses);
    }
}

/// How often the code reads each local, and how often it writes it.
struct Uses {
    reads: Vec<usize>,
    writes: Vec<usize>,
}

impl Uses {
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

fn block(statements: &mut [Statement], uses: &Uses) {
    for at in 0..statements.len() {
        blocks(&mut statements[at], &mut |statements| block(statements, uses));
        let (before, after) = statements.split_at_mut(at);
        let Some(Statement::Loop { condition, body, step, test_first: true }) = after.first_mut() else {
            continue;
        };
        let Some((index, list)) = counted(condition) else {
            continue;
        };
        // Its count and the element are what reads it, and each index comes once.
        let is_read_once = uses.reads[list.0] == 2 && uses.writes[list.0] == 1;
        if !is_read_once || uses.writes[index.0] != 2 || !is_next(step, index) || !is_made(before, list) {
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

/// Whether the statements before the loop give the local a list that a call made.
fn is_made(before: &[Statement], list: Local) -> bool {
    let set = before.iter().rev().take(2).find_map(|statement| match statement {
        Statement::Set(local, value) if *local == list => Some(value),
        _ => None,
    });

    set.is_some_and(|value| matches!(bare(value), Expression::Call(..) | Expression::Runtime(..)))
}
