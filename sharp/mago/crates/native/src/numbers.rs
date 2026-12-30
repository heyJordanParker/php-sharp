//! Has `Decimal` and `BigInteger` hold their number as one, and not as its text.
//!
//! Both keep a `string` in the standard library, which each operator reads as a number and writes again. The runtime's
//! number is a `string` whose digits are written once somebody reads them, and its functions of numbers read none. So
//! a value of the two classes keeps what an operator gave as it is, and every other read of it has the digits written.

use crate::builtins::WRITTEN;
use crate::mir::Binary;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk::Child;
use crate::walk::Node;
use crate::walk::children;
use crate::walk::each_in;
use crate::walk::parts;

/// The field of the two classes.
const TEXT: usize = 0;

struct Numbers {
    /// The two classes, where the program has them.
    classes: Vec<usize>,
    /// The functions that read a text as a number.
    readers: Vec<FunctionId>,
}

pub(crate) fn hold(program: &mut Program) {
    let is_number = |name: &[u8]| matches!(name, b"Sharp.Decimal" | b"Sharp.BigInteger");
    let classes: Vec<usize> =
        (0..program.classes.len()).filter(|&class| is_number(&program.classes[class].name)).collect();
    if classes.is_empty() {
        return;
    }
    let readers = (0..program.functions.len()).filter(|&id| reads_number(&program.functions[id])).map(FunctionId);
    let numbers = Numbers { readers: readers.collect(), classes };
    for function in &mut program.functions {
        let compared = numbers.compared(function);
        match (function.name.rsplit(|byte| *byte == b':').next(), compared) {
            (Some(b"op_Comparison"), Some(order)) => function.body = vec![Statement::Return(Some(order))],
            (Some(b"op_Equality"), Some(order)) => {
                let equal = Expression::Binary(Binary::Equal, Type::Int, Box::new(order), Box::new(Expression::Int(0)));
                function.body = vec![Statement::Return(Some(equal))];
            }
            _ => {
                for statement in &mut function.body {
                    parts(statement, &mut |child| numbers.child(child));
                }
            }
        }
    }
}

/// Whether the function is the `numberOf` of one of the classes, which the front has ask the runtime first.
fn reads_number(function: &Function) -> bool {
    matches!(function.body.first(), Some(Statement::Set(_, Expression::Runtime("sharp_number_of", ..))))
}

impl Numbers {
    /// The order of the function's two arguments, where it reads both as numbers of one of the classes.
    fn compared(&self, function: &Function) -> Option<Expression> {
        if function.parameters != 2 {
            return None;
        }
        let mut read = None;
        each_in(&function.body, &mut |node| {
            if let Node::Expression(Expression::Field(_, class, TEXT)) = node
                && self.classes.contains(&class.0)
            {
                read = Some(*class);
            }
        });
        let class = read?;
        let number = |local| Expression::Field(Box::new(Expression::Local(Local(local))), class, TEXT);

        Some(Expression::Runtime("sharp_number_compare", Type::Int, vec![number(0), number(1)]))
    }

    fn child(&self, child: Child<'_>) {
        match child {
            Child::Expression(expression) => self.expression(expression),
            Child::Statement(statement) => parts(statement, &mut |child| self.child(child)),
            Child::Statements(statements) => {
                for statement in statements {
                    parts(statement, &mut |child| self.child(child));
                }
            }
            Child::Place(Place::Field(object, ..)) => self.expression(object),
            Child::Place(Place::Element(outer, index)) => {
                self.child(Child::Place(outer));
                self.expression(index);
            }
            Child::Place(Place::Local(_)) => {}
        }
    }

    fn expression(&self, expression: &mut Expression) {
        match expression {
            Expression::New(class, _, values) if self.classes.contains(&class.0) => {
                for value in values {
                    self.kept(value);
                }
            }
            Expression::Call(function, values) if self.readers.contains(function) => {
                for value in values {
                    self.kept(value);
                }
            }
            Expression::Field(object, class, TEXT) if self.classes.contains(&class.0) => {
                self.expression(object);
                let text = std::mem::replace(expression, Expression::Int(0));
                *expression = Expression::Runtime(WRITTEN, Type::Text, vec![text]);
            }
            _ => children(expression, &mut |child| self.child(child)),
        }
    }

    /// A text that is read as a number alone, whose digits nobody needs.
    fn kept(&self, mut value: &mut Expression) {
        while let Expression::At(_, inner) = value {
            value = inner;
        }
        if let Expression::Runtime(WRITTEN, _, texts) = value
            && let Some(text) = texts.pop()
        {
            *value = text;

            return self.kept(value);
        }
        match value {
            Expression::Field(object, class, TEXT) if self.classes.contains(&class.0) => self.expression(object),
            value => self.expression(value),
        }
    }
}
