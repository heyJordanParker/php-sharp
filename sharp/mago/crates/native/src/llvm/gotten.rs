//! Reads a field right where a function that does nothing but read it is called.
//!
//! `items.groupBy((item) => item.kind)` asks a function for each key. A function gives what it returns to its caller to
//! hold, so it counted a holder of the text for each item, and its caller took it back. A field read in the caller is
//! lent, and no code writes to a text that lies far away.

use super::borrow::is_quiet;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::walk;
use crate::walk::Change;

pub(super) fn with_gotten(mut program: Program) -> Program {
    let gets: Vec<Option<(Local, Expression)>> = program.functions.iter().map(got).collect();
    for function in &mut program.functions {
        walk::statements(&mut function.body, &mut Gets(&gets));
    }

    program
}

/// The field the function gives, where it does nothing else, and the parameter that it reads it from.
fn got(function: &Function) -> Option<(Local, Expression)> {
    if function.asynchronous || function.yields.is_some() {
        return None;
    }
    let [Statement::Return(Some(field @ Expression::Field(..)))] = function.body.as_slice() else {
        return None;
    };
    let mut object = field;
    while let Expression::Field(held, ..) = object {
        object = &**held;
    }
    let Expression::Local(from) = object else {
        return None;
    };

    (from.0 < function.parameters).then(|| (*from, field.clone()))
}

/// What each function gives, by its number.
struct Gets<'program>(&'program [Option<(Local, Expression)>]);

impl Change for Gets<'_> {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        let Expression::Call(function, given) = found else {
            return false;
        };
        let Some((from, field)) = &self.0[function.0] else {
            return false;
        };
        if given.iter().enumerate().any(|(at, given)| at != from.0 && !is_quiet(given)) {
            return false;
        }
        let mut given = given.swap_remove(from.0);
        walk::expression(&mut given, self);
        let mut read = field.clone();
        let mut object = &mut read;
        while let Expression::Field(held, ..) = object {
            object = &mut **held;
        }
        *object = given;
        *found = read;

        true
    }
}
