//! Makes a value a loop makes anew in every turn in the memory of the one of the turn before.
//!
//! `let next = board; next[at] = player;` in a loop makes a copy of `board` in every turn, and lets go of the one of the
//! turn before. Where no other code holds that one, the elements go into it, and no memory is asked for or given back.
//! The runtime looks whether it can, so nothing rests on it here. The write that follows makes a copy in any case,
//! because `board` goes on to the next turn, and so does a write of `board` later in the turn. The parts a loop cuts a text into go the same way, and a text that is empty
//! again before a loop adds to it keeps its room.

use mago_hash::HashSet;

use super::borrow::Node;
use super::borrow::each_in;
use super::borrow::each_statement;
use super::borrow::each_written;
use super::borrow::without_site;
use super::borrow::written_alone;
use super::fused::in_blocks;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk;
use crate::walk::Change;

pub(super) fn with_copied(mut program: Program) -> Program {
    for function in &mut program.functions {
        in_statements(&mut function.body, &function.locals, None);
    }

    program
}

/// Changes the copies in the statements, which stand in a loop that writes the locals `written`, or in none.
fn in_statements(statements: &mut [Statement], kinds: &[Type], written: Option<&HashSet<Local>>) {
    if let Some(written) = written {
        for at in 1..statements.len() {
            let (before, after) = statements.split_at_mut(at);
            let (Some(Statement::Set(copy, value)), [next, ..]) = (before.last_mut(), &*after) else {
                continue;
            };
            let Expression::Local(list) = without_site(value) else {
                continue;
            };
            let symbol = match kinds.get(copy.0) {
                Some(Type::List(Element::Word)) => "sharp_list_copy_words",
                Some(Type::List(Element::Byte)) => "sharp_list_copy_bytes",
                _ => continue,
            };
            let changes = written_alone(&Expression::Int(0), std::slice::from_ref(next), &[]);
            // Of two lists that are one, whichever is written first becomes a copy.
            let is_copied = if written.contains(list) { surely_writes(after, *list) } else { changes.contains(copy) };
            if copy == list || !is_copied {
                continue;
            }
            let given = vec![Expression::Local(*list), Expression::Local(*copy)];
            *value = Expression::Runtime(symbol, kinds[copy.0], given);
        }
    }
    for statement in statements {
        match statement {
            Statement::If { then, otherwise, .. } => {
                in_statements(then, kinds, written);
                in_statements(otherwise, kinds, written);
            }
            Statement::Loop { .. } => {
                let own = written.is_none().then(|| {
                    let mut own = HashSet::default();
                    each_statement(statement, &mut |node| {
                        each_written(node, &mut |local| {
                            own.insert(local);
                        });
                    });

                    own
                });
                let Statement::Loop { body, .. } = statement else { continue };
                cut_again(body);
                if written.is_none() {
                    empty_again(body);
                }
                in_statements(body, kinds, written.or(own.as_ref()));
            }
            Statement::Try { body, catches, finally } => {
                in_statements(body, kinds, written);
                for catch in catches {
                    in_statements(&mut catch.body, kinds, written);
                }
                in_statements(finally, kinds, written);
            }
            _ => {}
        }
    }
}

/// Whether each turn of a loop that runs the statements, and that goes on after them, writes the list's elements.
fn surely_writes(statements: &[Statement], list: Local) -> bool {
    for statement in statements {
        let writes = match statement {
            Statement::If { then, otherwise, .. } => surely_writes(then, list) && surely_writes(otherwise, list),
            Statement::Loop { condition, body, test_first, .. } => {
                (!test_first || *without_site(condition) == Expression::Bool(true)) && surely_writes(body, list)
            }
            Statement::Try { .. } => false,
            statement => written_alone(&Expression::Int(0), std::slice::from_ref(statement), &[]).contains(&list),
        };
        if writes {
            return true;
        }
        let mut goes_on = false;
        each_statement(statement, &mut |node| goes_on |= matches!(node, Node::Statement(Statement::Continue(_))));
        if goes_on || matches!(statement, Statement::Break(_) | Statement::Return(_) | Statement::Throw(_)) {
            return false;
        }
    }

    false
}

/// Gives the cut that a turn starts with the part of the turn before, unless the turn hands its part on.
fn cut_again(body: &mut [Statement]) {
    let Some((Statement::Set(part, value), turn)) = body.split_first_mut() else {
        return;
    };
    let mut value = value;
    while let Expression::At(_, inner) = value {
        value = inner;
    }
    let Expression::Mutate("sharp_text_next_part" | "sharp_text_next_line", _, given, _) = value else {
        return;
    };
    let is_part = |value: &Expression| *without_site(value) == Expression::Local(*part);
    let mut goes = false;
    each_in(turn, &mut |node| {
        goes |= match node {
            Node::Statement(Statement::Append(_, value)) => is_part(value),
            Node::Expression(Expression::Put(_, _, Some(value), _)) => is_part(value),
            _ => false,
        };
    });
    if let Some(last) = given.last_mut()
        && !goes
    {
        *last = Expression::Local(*part);
    }
}

/// Has each text that the body adds to and makes empty keep its room, unless it hands the text on.
fn empty_again(body: &mut Vec<Statement>) {
    let (mut grows, mut goes) = (HashSet::default(), HashSet::default());
    let local = |value: &Expression| match without_site(value) {
        Expression::Local(local) => Some(*local),
        _ => None,
    };
    each_in(body, &mut |node| match node {
        Node::Statement(Statement::Append(_, value)) => goes.extend(local(value)),
        Node::Expression(Expression::Put(_, _, Some(value), _)) => goes.extend(local(value)),
        Node::Expression(Expression::Assign(text, value)) => {
            if let Expression::Join(parts) = without_site(value)
                && parts.first().and_then(local) == Some(*text)
            {
                grows.insert(*text);
            }
        }
        _ => {}
    });
    grows.retain(|text| !goes.contains(text));
    if !grows.is_empty() {
        walk::statements(body, &mut Emptied(&grows));
        in_blocks(body, &mut |statements| {
            for statement in statements {
                if let Statement::Set(text, value) = statement
                    && grows.contains(text)
                {
                    emptied(*text, value);
                }
            }
        });
    }
}

/// Has the expression that makes the text empty keep its room.
fn emptied(text: Local, value: &mut Expression) {
    if matches!(without_site(value), Expression::Text(bytes) if bytes.is_empty()) {
        let given = vec![Expression::Local(text), Expression::Text(Vec::new())];
        *value = Expression::Runtime("sharp_text_emptied", Type::Text, given);
    }
}

struct Emptied<'texts>(&'texts HashSet<Local>);

impl Change for Emptied<'_> {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        if let Expression::Assign(text, value) = found
            && self.0.contains(text)
        {
            emptied(*text, value);
        }

        false
    }
}
