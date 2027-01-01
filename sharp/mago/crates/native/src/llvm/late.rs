//! Reads an object from a field where the code that needs it runs, and not ahead of it.
//!
//! `const left = node.left; if (lean > 1 && left != null) { … }` counts a holder of the object in every run, as the code
//! after the condition may write the field. Most runs never get there. Where nothing in between can change the field, the
//! condition asks the field itself, and the local takes the object in the code that the condition guards.

use super::borrow::each_in;
use super::borrow::each_named;
use super::borrow::each_statement;
use super::borrow::each_written;
use super::borrow::is_quiet;
use super::borrow::without_site;
use super::flattened::Unset;
use super::flattened::is_set;
use super::flattened::unset;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk;
use crate::walk::Change;

pub(super) fn with_late(mut program: Program) -> Program {
    let unset = unset(&program);
    for function in &mut program.functions {
        if function.asynchronous || function.yields.is_some() {
            continue;
        }
        let named = named(function);
        in_statements(&mut function.body, &named, &unset);
    }

    program
}

/// How many places name each local that holds an object which one of them alone gives it, and none for any other.
fn named(function: &Function) -> Vec<Option<usize>> {
    let (mut writes, mut names) = (vec![0usize; function.locals.len()], vec![0usize; function.locals.len()]);
    each_in(&function.body, &mut |node| {
        each_written(node, &mut |local| writes[local.0] += 1);
        each_named(node, &mut |local| names[local.0] += 1);
    });
    let holds = |local: usize| local >= function.parameters && function.locals[local] == Type::Object;

    (0..names.len()).map(|local| (writes[local] == 1 && holds(local)).then_some(names[local])).collect()
}

fn in_statements(statements: &mut Vec<Statement>, named: &[Option<usize>], unset: &Unset) {
    for at in (0..statements.len()).rev() {
        if let Some(to) = moves_to(&statements[at..], named, unset) {
            let Statement::Set(local, field) = statements.remove(at) else {
                return;
            };
            move_into(&mut statements[at + to - 1], local, &field);
        }
    }
    for statement in statements {
        match statement {
            Statement::If { then, otherwise, .. } => {
                in_statements(then, named, unset);
                in_statements(otherwise, named, unset);
            }
            Statement::Loop { body, .. } | Statement::ForEach { body, .. } => in_statements(body, named, unset),
            Statement::Try { body, catches, finally } => {
                in_statements(body, named, unset);
                for catch in catches {
                    in_statements(&mut catch.body, named, unset);
                }
                in_statements(finally, named, unset);
            }
            _ => {}
        }
    }
}

/// The one statement that names the local which the first one sets, where that may as well read the field itself.
fn moves_to(statements: &[Statement], named: &[Option<usize>], unset: &Unset) -> Option<usize> {
    let (Statement::Set(local, field), rest) = statements.split_first()? else {
        return None;
    };
    // What moves names the local it reads from in other places, so that one is none that moves itself.
    let from = read_from(field, unset).filter(|from| named[from.0].is_none())?;
    let others = named[local.0]?.checked_sub(1).filter(|others| *others > 0)?;
    let place = rest.iter().position(|statement| names(statement, *local) > 0)?;
    let Statement::If { condition, .. } = &rest[place] else {
        return None;
    };
    let keeps = is_quiet(condition) && rest[..place].iter().all(|statement| stays(statement, from));

    (keeps && names(&rest[place], *local) == others).then_some(place + 1)
}

/// The local whose object the expression reads a field of, where that field always holds a value.
fn read_from(field: &Expression, unset: &Unset) -> Option<Local> {
    match without_site(field) {
        field @ Expression::Field(object, ..) if is_set(field, unset) => match without_site(object) {
            Expression::Local(local) => Some(*local),
            _ => None,
        },
        _ => None,
    }
}

/// How many places in the statement name the local.
fn names(statement: &Statement, local: Local) -> usize {
    let mut names = 0;
    each_statement(statement, &mut |node| each_named(node, &mut |named| names += usize::from(named == local)));

    names
}

/// Whether code after the statement finds each field as it was, and the local too.
fn stays(statement: &Statement, from: Local) -> bool {
    let leaves = |statements: &[Statement]| {
        let ends = matches!(statements.last(), Some(Statement::Return(_) | Statement::Throw(_)));

        ends || statements.iter().all(|statement| stays(statement, from))
    };
    match statement {
        Statement::Line(_) => true,
        Statement::Set(local, value) => *local != from && is_quiet(value),
        Statement::If { condition, then, otherwise } => is_quiet(condition) && leaves(then) && leaves(otherwise),
        _ => false,
    }
}

fn move_into(statement: &mut Statement, local: Local, field: &Expression) {
    let Statement::If { condition, then, otherwise } = statement else {
        return;
    };
    walk::expression(condition, &mut Read { local, field });
    for branch in [then, otherwise] {
        if branch.iter().any(|statement| names(statement, local) > 0) {
            branch.insert(0, Statement::Set(local, field.clone()));
        }
    }
}

/// Reads the field where the local was read.
struct Read<'field> {
    local: Local,
    field: &'field Expression,
}

impl Change for Read<'_> {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        let is_read = *found == Expression::Local(self.local);
        if is_read {
            *found = self.field.clone();
        }

        is_read
    }
}
