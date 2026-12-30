//! Writes a `List` of `string`s that only becomes one `string` as that `string` from the start.
//!
//! Code that writes a longer text often collects its parts, and joins them at the end: `parts.add(name);` in a loop, and
//! `parts.join(", ")` after it. Where a function does nothing else with the list, each part goes to the end of the text
//! right away, so no part is kept, and none is copied twice.

use std::collections::BTreeMap;

use super::borrow::Node;
use super::borrow::each_in;
use super::borrow::without_site;
use crate::mir::Binary;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk;
use crate::walk::Change;

pub(super) fn with_joined(mut program: Program) -> Program {
    let joins: Vec<bool> = program.functions.iter().map(is_join).collect();
    for function in &mut program.functions {
        let mut parts = found(function, &joins);
        if parts.0.is_empty() {
            continue;
        }
        for built in parts.0.values_mut() {
            function.locals.push(Type::Text);
            built.text = Local(function.locals.len() - 1);
            function.locals.push(Type::Int);
            built.count = Local(function.locals.len() - 1);
        }
        let mut body = function.body.clone();
        parts.statements(&mut body);
        walk::statements(&mut body, &mut Joins { parts: &parts, joins: &joins });
        let mut left = Names(vec![0; function.locals.len()]);
        walk::statements(&mut body, &mut left);
        // A list a part of an expression makes, which no statement here writes, leaves the function as it is.
        if parts.0.keys().all(|&list| left.0[list] == 0) {
            function.body = body;
        }
    }

    program
}

/// Whether the function does nothing but join its first argument with its second one between the parts.
pub(super) fn is_join(function: &Function) -> bool {
    let [Statement::Return(Some(value))] = function.body.as_slice() else {
        return false;
    };

    matches!(without_site(value), Expression::Runtime("sharp_implode", _, given)
        if matches!(given.as_slice(), [separator, list]
            if *without_site(separator) == Expression::Local(Local(1))
                && *without_site(list) == Expression::Local(Local(0))))
}

/// The list and what goes between its parts, where the expression joins one that a local holds.
fn joined<'value>(value: &'value Expression, joins: &[bool]) -> Option<(Local, &'value [u8])> {
    let (list, separator) = match value {
        Expression::Call(called, given) if joins[called.0] => match given.as_slice() {
            [list, separator] => (list, separator),
            _ => return None,
        },
        Expression::Runtime("sharp_implode", _, given) => match given.as_slice() {
            [separator, list] => (list, separator),
            _ => return None,
        },
        _ => return None,
    };
    let (Expression::Local(list), Expression::Text(separator)) = (without_site(list), without_site(separator)) else {
        return None;
    };

    Some((*list, separator))
}

/// The locals that hold the text of a list so far, and how many parts it has, and what goes between them.
struct Built {
    text: Local,
    count: Local,
    separator: Vec<u8>,
    counts: bool,
}

struct Parts(BTreeMap<usize, Built>);

/// Each list the function only adds to, counts, and joins in one way.
fn found(function: &Function, joins: &[bool]) -> Parts {
    let mut found: BTreeMap<usize, Built> = BTreeMap::new();
    let mut other = Vec::new();
    let mut understood = vec![0; function.locals.len()];
    let is_list =
        |local: Local| local.0 >= function.parameters && function.locals[local.0] == Type::List(Element::Counted);
    each_in(&function.body, &mut |node| match node {
        Node::Expression(value) => {
            if let Some((list, separator)) = joined(value, joins)
                && is_list(list)
            {
                understood[list.0] += 1;
                let built = found.entry(list.0).or_insert_with(|| Built {
                    text: list,
                    count: list,
                    separator: separator.to_vec(),
                    counts: !separator.is_empty(),
                });
                if built.separator != separator {
                    other.push(list.0);
                }
            }
            if let Expression::Count(list) = value
                && let Expression::Local(list) = without_site(list)
            {
                understood[list.0] += 1;
            }
        }
        Node::Statement(Statement::Append(Place::Local(list), _)) => understood[list.0] += 1,
        Node::Statement(Statement::Set(list, value)) if matches!(without_site(value), Expression::List(..)) => {
            understood[list.0] += 1;
        }
        _ => {}
    });
    if found.is_empty() {
        return Parts(found);
    }
    each_in(&function.body, &mut |node| {
        if let Node::Expression(Expression::Count(list)) = node
            && let Expression::Local(list) = without_site(list)
            && let Some(built) = found.get_mut(&list.0)
        {
            built.counts = true;
        }
    });
    let mut names = Names(vec![0; function.locals.len()]);
    walk::statements(&mut function.body.clone(), &mut names);
    found.retain(|list, _| names.0[*list] == understood[*list] && !other.contains(list));

    Parts(found)
}

/// How many places name each local.
struct Names(Vec<usize>);

impl Change for Names {
    fn local(&mut self, local: &mut Local) {
        self.0[local.0] += 1;
    }
}

impl Parts {
    fn statements(&self, statements: &mut Vec<Statement>) {
        let mut at = 0;
        while at < statements.len() {
            if let Some(written) = self.written(&statements[at]) {
                let count = written.len();
                statements.splice(at..=at, written);
                at += count;
                continue;
            }
            match &mut statements[at] {
                Statement::If { then, otherwise, .. } => {
                    self.statements(then);
                    self.statements(otherwise);
                }
                Statement::Loop { body, step, .. } => {
                    self.statements(body);
                    self.statements(step);
                }
                Statement::ForEach { body, .. } => self.statements(body),
                Statement::Try { body, catches, finally } => {
                    self.statements(body);
                    for catch in catches {
                        self.statements(&mut catch.body);
                    }
                    self.statements(finally);
                }
                _ => {}
            }
            at += 1;
        }
    }

    /// What the statement does to the text, where it makes or adds to a list of parts.
    fn written(&self, statement: &Statement) -> Option<Vec<Statement>> {
        let (built, parts, before) = match statement {
            Statement::Set(list, value) => match without_site(value) {
                Expression::List(_, items) => (self.0.get(&list.0)?, items.as_slice(), None),
                _ => return None,
            },
            Statement::Append(Place::Local(list), value) => {
                let built = self.0.get(&list.0)?;

                (built, std::slice::from_ref(value), Some(Expression::Local(built.count)))
            }
            _ => return None,
        };
        let mut text = Vec::new();
        if let Some(count) = &before {
            text.push(Expression::Local(built.text));
            if !built.separator.is_empty() {
                let none =
                    Expression::Binary(Binary::Equal, Type::Int, Box::new(count.clone()), Box::new(Expression::Int(0)));
                let separator = Expression::Text(built.separator.clone());
                let between = Expression::Conditional(
                    Box::new(none),
                    Box::new(Expression::Text(Vec::new())),
                    Box::new(separator),
                );
                text.push(between);
            }
        }
        for (place, part) in parts.iter().enumerate() {
            if place > 0 && !built.separator.is_empty() {
                text.push(Expression::Text(built.separator.clone()));
            }
            text.push(part.clone());
        }
        let text = if text.is_empty() { Expression::Text(Vec::new()) } else { Expression::Join(text) };
        let mut written = match before {
            Some(_) => vec![Statement::Evaluate(Expression::Assign(built.text, Box::new(text)))],
            None => vec![Statement::Set(built.text, text)],
        };
        if built.counts {
            let more = Expression::Int(i64::try_from(parts.len()).unwrap_or(i64::MAX));
            let count = match before {
                Some(count) => Expression::Binary(Binary::Add, Type::Int, Box::new(count), Box::new(more)),
                None => more,
            };
            written.push(Statement::Set(built.count, count));
        }

        Some(written)
    }
}

/// Reads the text in place of a list, and how many parts it has.
struct Joins<'function> {
    parts: &'function Parts,
    joins: &'function [bool],
}

impl Change for Joins<'_> {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        let read = match &*found {
            Expression::Count(list) => match without_site(list) {
                Expression::Local(list) => self.parts.0.get(&list.0).map(|built| Expression::Local(built.count)),
                _ => None,
            },
            value => joined(value, self.joins)
                .and_then(|(list, _)| self.parts.0.get(&list.0))
                .map(|built| Expression::Runtime("sharp_text_fitted", Type::Text, vec![Expression::Local(built.text)])),
        };
        let Some(read) = read else {
            return false;
        };
        *found = read;

        true
    }
}
