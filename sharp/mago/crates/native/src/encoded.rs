//! Has `Json.encode` write a collection where it lies.
//!
//! The method takes a value of any type, so a call of it makes another list or table of the collection first, with each
//! element as a value of any type. The place that calls it knows the type. So each shape gets a copy of the method that
//! takes the collection itself, and gives the runtime its shape along with it.

use mago_hash::HashMap;

use crate::kinds::Kinds;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Type;
use crate::take::bare;
use crate::take::bare_mut;
use crate::walk::Child;
use crate::walk::Node;
use crate::walk::children;
use crate::walk::each_in;
use crate::walk::parts;

/// The runtime's function that writes a value of any type, and a collection whose conversion to one it is given.
pub(crate) const ENCODE: &str = "sharp_json_encode";

/// The value the method takes.
const VALUE: Local = Local(0);

struct Encoders {
    /// Whether each function is the method.
    encodes: Vec<bool>,
    kinds: Kinds,
    copies: HashMap<(usize, Vec<u8>, Type), FunctionId>,
    /// What the copies are made of, in their order.
    made: Vec<(usize, Vec<u8>, Type)>,
}

pub(crate) fn encode(program: &mut Program) {
    let encodes: Vec<bool> = program.functions.iter().map(encodes).collect();
    if !encodes.contains(&true) {
        return;
    }
    let kinds = Kinds::of(&program.classes, &program.functions);
    let mut found = Encoders { encodes, kinds, copies: HashMap::default(), made: Vec::new() };
    for (at, function) in program.functions.iter_mut().enumerate() {
        for statement in &mut function.body {
            parts(statement, &mut |child| found.child(child, at));
        }
    }
    for (of, shape, kind) in found.made {
        let mut copy = program.functions[of].clone();
        copy.locals[VALUE.0] = kind;
        for statement in &mut copy.body {
            parts(statement, &mut |child| collect(child, &shape));
        }
        program.functions.push(copy);
    }
}

/// Whether the function is the method, which does nothing with the value but write it.
fn encodes(function: &Function) -> bool {
    if function.name != b"Json::encode" || function.locals.first() != Some(&Type::Mixed) {
        return false;
    }
    let (mut reads, mut writes) = (0, 0);
    each_in(&function.body, &mut |node| {
        reads += usize::from(matches!(node, Node::Expression(Expression::Local(VALUE) | Expression::Assign(VALUE, _))));
        if let Node::Expression(Expression::Runtime(ENCODE, _, taken)) = node {
            writes += usize::from(bare(&taken[0]) == &Expression::Local(VALUE));
        }
    });

    reads == 1 && writes == 1
}

impl Encoders {
    fn child(&mut self, child: Child<'_>, at: usize) {
        match child {
            Child::Statement(statement) => parts(statement, &mut |child| self.child(child, at)),
            Child::Statements(statements) => {
                for statement in statements {
                    parts(statement, &mut |child| self.child(child, at));
                }
            }
            Child::Expression(expression) => {
                children(expression, &mut |child| self.child(child, at));
                self.call(expression, at);
            }
            Child::Place(_) => {}
        }
    }

    /// Gives the collection itself to a copy of the method, where the call converts one.
    fn call(&mut self, expression: &mut Expression, at: usize) {
        let Expression::Call(called, arguments) = expression else {
            return;
        };
        let Some(value) = arguments.first_mut().filter(|_| self.encodes.get(called.0) == Some(&true)) else {
            return;
        };
        let Expression::Collected(shape, held) = bare_mut(value) else {
            return;
        };
        let Some(kind @ (Type::List(_) | Type::Table { .. })) = self.kinds.kind(at, held) else {
            return;
        };
        let wanted = (called.0, shape.clone(), kind);
        let next = FunctionId(self.encodes.len() + self.made.len());
        *called = *self.copies.entry(wanted.clone()).or_insert_with(|| {
            self.made.push(wanted);

            next
        });
        *value = std::mem::replace(&mut **held, Expression::Int(0));
    }
}

/// Has the runtime take the collection with its shape in the place of a value of any type.
fn collect(child: Child<'_>, shape: &[u8]) {
    match child {
        Child::Statement(statement) => parts(statement, &mut |child| collect(child, shape)),
        Child::Statements(statements) => {
            for statement in statements {
                parts(statement, &mut |child| collect(child, shape));
            }
        }
        Child::Expression(expression) => {
            if let Expression::Runtime(ENCODE, _, taken) = expression {
                taken[0] = Expression::Collected(shape.to_vec(), Box::new(Expression::Local(VALUE)));
            } else {
                children(expression, &mut |child| collect(child, shape));
            }
        }
        Child::Place(_) => {}
    }
}
