//! Writes a local that is given one of two objects as a branch, `if (test) { at = left; } else { at = right; }` for
//! `at = test ? left : right`. Then each write gives the local what one read leads to, which counts nothing where the
//! local only goes along the heap. What a `??` gives stays one value, which other passes know.

use crate::mir::Expression;
use crate::mir::Program;
use crate::mir::Site;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk::blocks;

pub(crate) fn branch(program: &mut Program) {
    for function in &mut program.functions {
        block(&mut function.body, &function.locals);
    }
}

fn block(statements: &mut [Statement], locals: &[Type]) {
    for statement in statements {
        if let Some(branches) = branches(statement, locals) {
            *statement = branches;
        }
        blocks(statement, &mut |statements| block(statements, locals));
    }
}

/// The branch the statement is, where it gives a counted local one of two values.
fn branches(statement: &Statement, locals: &[Type]) -> Option<Statement> {
    let mut sites = Vec::new();
    let (local, value) = match statement {
        Statement::Set(local, value) => (*local, value),
        Statement::Evaluate(value) => match placed(value, &mut sites) {
            Expression::Assign(local, value) => (*local, &**value),
            _ => return None,
        },
        _ => return None,
    };
    let Expression::Conditional(condition, one, other) = placed(value, &mut sites) else {
        return None;
    };
    let is_default = matches!(placed(condition, &mut Vec::new()), Expression::IsNull(_));
    if !locals[local.0].is_counted() || is_default || is_simple(condition) {
        return None;
    }
    let at = |value: &Expression| {
        sites.iter().rev().fold(value.clone(), |value, site| Expression::At((*site).clone(), Box::new(value)))
    };
    let set = |value: &Expression| vec![Statement::Set(local, at(value))];

    Some(Statement::If { condition: at(condition), then: set(one), otherwise: set(other) })
}

fn placed<'body>(mut expression: &'body Expression, sites: &mut Vec<&'body Site>) -> &'body Expression {
    while let Expression::At(site, inner) = expression {
        sites.push(site);
        expression = inner;
    }

    expression
}

/// Whether the condition only reads locals and numbers, which a processor chooses by with no branch.
fn is_simple(condition: &Expression) -> bool {
    match condition {
        Expression::Local(_) | Expression::Int(_) | Expression::Float(_) | Expression::Bool(_) => true,
        Expression::At(_, value) | Expression::Unary(_, value) | Expression::IsNull(value) => is_simple(value),
        Expression::Binary(_, _, one, other) => is_simple(one) && is_simple(other),
        _ => false,
    }
}
