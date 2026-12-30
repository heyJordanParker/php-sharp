//! Compares the arguments of `Math.max` and `Math.min` where they stand, with no `List` of them.
//!
//! Both take as many numbers as a call gives, in a `List`. Most calls write two, so each of those would make a `List`
//! and join it to the first number to find the greater one.

use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk::Child;
use crate::walk::children;
use crate::walk::each_child;
use crate::walk::parts;

/// What compares two numbers as each function compares all of its own, where it does nothing else.
struct Greatest(Vec<Option<&'static str>>);

pub(crate) fn compare(program: &mut Program) {
    let greatest = Greatest(program.functions.iter().map(compares).collect());
    if greatest.0.iter().all(Option::is_none) {
        return;
    }
    for function in &mut program.functions {
        for statement in &mut function.body {
            parts(statement, &mut |child| greatest.child(child));
        }
    }
}

fn compares(function: &Function) -> Option<&'static str> {
    let [Statement::Return(Some(value))] = function.body.as_slice() else {
        return None;
    };
    let Expression::Runtime(symbol, _, lists) = bare(value) else {
        return None;
    };
    let two = match *symbol {
        "sharp_max" => "sharp_greater_int",
        "sharp_min" => "sharp_lesser_int",
        _ => return None,
    };
    let [Expression::ListJoin(Element::Word, first, rest)] = lists.as_slice() else {
        return None;
    };
    let is_first = matches!(&**first, Expression::List(Element::Word, items) if matches!(items.as_slice(), [Expression::Local(Local(0))]));

    (is_first && **rest == Expression::Local(Local(1))).then_some(two)
}

fn bare(mut expression: &Expression) -> &Expression {
    while let Expression::At(_, inner) = expression {
        expression = inner;
    }

    expression
}

impl Greatest {
    fn child(&self, child: Child<'_>) {
        each_child(child, &mut |expression| {
            children(expression, &mut |child| self.child(child));
            self.expression(expression);
        });
    }

    fn expression(&self, expression: &mut Expression) {
        let Expression::Call(function, arguments) = expression else {
            return;
        };
        let Some(two) = self.0[function.0] else {
            return;
        };
        if !matches!(arguments.as_slice(), [_, Expression::List(Element::Word, _)]) {
            return;
        }
        let (Some(Expression::List(_, rest)), Some(first)) = (arguments.pop(), arguments.pop()) else {
            return;
        };
        *expression = rest
            .into_iter()
            .fold(first, |greatest, number| Expression::Runtime(two, Type::Int, vec![greatest, number]));
    }
}
