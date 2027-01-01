//! Reads the code point of one character, and makes the character of one, with no list and no encoding looked up.
//!
//! `letter.codePoints()[0]` is how a program asks which letter it has, and `(97 + place).toCharacter()` how it makes one.
//! The first makes a list to read one element of it, and the second goes through the tables of every encoding PHP knows.

use crate::characters::WRITTEN;
use crate::mir::Binary;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::mir::Unary;
use crate::walk::Child;
use crate::walk::Node;
use crate::walk::children;
use crate::walk::each;
use crate::walk::each_child;
use crate::walk::parts;

/// The runtime's code point of the character at an index of a text, or -1 where the text has none.
pub(crate) const POINT: &str = "sharp_text_point_at";

/// What a function of the library does with its one argument.
enum Does {
    /// It gives the code point of each character.
    Lists,
    /// It gives the character of the code point, or what else this says where there is none.
    Makes(Expression),
}

pub(crate) fn read(program: &mut Program) {
    let does: Vec<Option<Does>> = program.functions.iter().map(does).collect();
    for function in &mut program.functions {
        let mut points = Points { does: &does, locals: &mut function.locals };
        for statement in &mut function.body {
            points.statement(statement);
        }
    }
}

fn bare(mut expression: &Expression) -> &Expression {
    while let Expression::At(_, inner) = expression {
        expression = inner;
    }

    expression
}

fn does(function: &Function) -> Option<Does> {
    let [Statement::Return(Some(value))] = function.body.as_slice() else {
        return None;
    };
    let given = |taken: &Expression| *taken == Expression::Local(Local(0));
    match bare(value) {
        Expression::Runtime("sharp_code_points", _, taken) if given(&taken[0]) => Some(Does::Lists),
        Expression::Conditional(condition, character, other) => {
            let Expression::Then(made, is_made) = bare(condition) else {
                return None;
            };
            let Expression::Assign(local, made) = bare(made) else {
                return None;
            };
            let Expression::Runtime("sharp_mb_chr", _, taken) = bare(made) else {
                return None;
            };
            let read = Expression::Local(*local);
            let is_null = Expression::IsNull(Box::new(read.clone()));
            let is_utf8 =
                matches!(taken.as_slice(), [point, Expression::Text(name)] if given(point) && name == b"UTF-8");
            let mut reads = false;
            each(other, &mut |node| reads |= matches!(node, Node::Expression(Expression::Local(_))));

            (is_utf8 && !reads && **character == read && **is_made == Expression::Unary(Unary::Not, Box::new(is_null)))
                .then(|| Does::Makes((**other).clone()))
        }
        _ => None,
    }
}

struct Points<'all> {
    does: &'all [Option<Does>],
    locals: &'all mut Vec<Type>,
}

impl Points<'_> {
    fn statement(&mut self, statement: &mut Statement) {
        parts(statement, &mut |child| self.child(child));
    }

    fn child(&mut self, child: Child<'_>) {
        match child {
            Child::Statement(statement) => self.statement(statement),
            Child::Statements(statements) => statements.iter_mut().for_each(|statement| self.statement(statement)),
            child => each_child(child, &mut |expression| self.expression(expression)),
        }
    }

    fn local(&mut self, kind: Type) -> Local {
        self.locals.push(kind);

        Local(self.locals.len() - 1)
    }

    /// The text whose code points the expression lists.
    fn listed<'list>(&self, list: &'list mut Expression) -> Option<&'list mut Expression> {
        match list {
            Expression::At(_, list) => self.listed(list),
            Expression::Runtime("sharp_code_points", _, taken) => taken.first_mut(),
            Expression::Call(function, taken) if matches!(self.does[function.0], Some(Does::Lists)) => {
                taken.first_mut()
            }
            _ => None,
        }
    }

    fn expression(&mut self, expression: &mut Expression) {
        children(expression, &mut |child| self.child(child));
        match expression {
            Expression::Index(list, index, Type::Int) => {
                let (Expression::Int(at @ 0..), Some(text)) = (bare(index), self.listed(list)) else {
                    return;
                };
                let at = Expression::Int(*at);
                let first = if let Expression::Local(_) = text {
                    None
                } else {
                    let held = self.local(Type::Text);
                    let value = std::mem::replace(text, Expression::Local(held));

                    Some(Expression::Assign(held, Box::new(value)))
                };
                let text = text.clone();
                let point = self.local(Type::Int);
                let asked = Expression::Runtime(POINT, Type::Int, vec![text, at]);
                // Where there is none, the read of the list fails as it is written.
                let fails = std::mem::replace(expression, Expression::Int(0));
                let read = given(point, asked, Expression::Local(point), fails);
                *expression = match first {
                    Some(first) => Expression::Then(Box::new(first), Box::new(read)),
                    None => read,
                };
            }
            Expression::Call(function, taken) => {
                let Some(Does::Makes(other)) = &self.does[function.0] else {
                    return;
                };
                let point = taken.pop().unwrap_or(Expression::Int(-1));
                let character = self.local(Type::Int);
                let asked = Expression::Runtime("sharp_text_character_numbered", Type::Int, vec![point]);
                let made = Expression::Runtime(WRITTEN, Type::Text, vec![Expression::Local(character)]);
                *expression = given(character, asked, made, other.clone());
            }
            _ => {}
        }
    }
}

/// `value`, which reads the local that holds what was asked, where that is no -1, and else `other`.
fn given(local: Local, asked: Expression, value: Expression, other: Expression) -> Expression {
    let held = Box::new(Expression::Assign(local, Box::new(asked)));
    let is_there = Expression::Binary(Binary::GreaterOrEqual, Type::Int, held, Box::new(Expression::Int(0)));

    Expression::Conditional(Box::new(is_there), Box::new(value), Box::new(other))
}
