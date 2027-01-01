//! A function that is told by a `true` or a `false` which of its branches to take, once for each it is told.
//!
//! `text.contains(part)` asks its one function without `ignoreCase`, which then still holds the code for both. A call
//! that writes a literal there goes to a copy of the function with the one branch, so what the next passes find out
//! about the function holds of the branch that runs.

use mago_hash::HashMap;

use crate::llvm::borrow::changed_by;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::walk::Child;
use crate::walk::Node;
use crate::walk::blocks;
use crate::walk::children;
use crate::walk::each_child;
use crate::walk::each_in;
use crate::walk::parts;

/// What a call tells a function by literals, each with the parameter it is for.
type Told = Vec<(Local, bool)>;

struct Copies {
    functions: Vec<Function>,
    /// The parameters of each function that say which branch it takes.
    asks: Vec<Vec<Local>>,
    made: HashMap<(usize, Told), FunctionId>,
}

pub(crate) fn branch(program: &mut Program) {
    let functions = std::mem::take(&mut program.functions);
    let asks = functions.iter().map(asks).collect();
    let mut copies = Copies { functions, asks, made: HashMap::default() };
    let mut at = 0;
    while at < copies.functions.len() {
        // A call of the function itself copies it as it was.
        let mut body = copies.functions[at].body.clone();
        for statement in &mut body {
            parts(statement, &mut |child| copies.child(child));
        }
        copies.functions[at].body = body;
        at += 1;
    }
    program.functions = copies.functions;
}

/// The parameters that the function never writes, and that a branch of it asks for.
fn asks(function: &Function) -> Vec<Local> {
    let (mut asked, mut written) = (Vec::new(), Vec::new());
    each_in(&function.body, &mut |node| {
        changed_by(node, &mut |local| written.push(local));
        let condition = match node {
            Node::Expression(Expression::Conditional(condition, ..)) => bare(condition),
            Node::Statement(Statement::If { condition, .. }) => bare(condition),
            Node::Expression(Expression::Address(local)) => return written.push(*local),
            _ => return,
        };
        if let Expression::Local(local) = condition
            && local.0 < function.parameters
        {
            asked.push(*local);
        }
    });
    asked.retain(|local| !written.contains(local));
    asked.sort_unstable_by_key(|local| local.0);
    asked.dedup();

    asked
}

fn bare(mut expression: &Expression) -> &Expression {
    while let Expression::At(_, inner) = expression {
        expression = inner;
    }

    expression
}

/// Writes the parts of the statements with what is told, and each branch it decides in the place of its test.
fn block(statements: &mut Vec<Statement>, told: &Told) {
    let mut written = Vec::with_capacity(statements.len());
    for mut statement in std::mem::take(statements) {
        parts(&mut statement, &mut |child| {
            if !matches!(child, Child::Statement(_) | Child::Statements(_)) {
                each_child(child, &mut |expression| decide(expression, told));
            }
        });
        blocks(&mut statement, &mut |statements| block(statements, told));
        match statement {
            Statement::If { condition, then, otherwise } if let Expression::Bool(says) = *bare(&condition) => {
                written.extend(if says { then } else { otherwise });
            }
            statement => written.push(statement),
        }
    }
    *statements = written;
}

fn decide(expression: &mut Expression, told: &Told) {
    if let Expression::Local(local) = expression
        && let Some((_, says)) = told.iter().find(|(asked, _)| asked == local)
    {
        *expression = Expression::Bool(*says);
        return;
    }
    children(expression, &mut |child| each_child(child, &mut |expression| decide(expression, told)));
    if let Expression::Conditional(condition, then, otherwise) = expression
        && let Expression::Bool(says) = *bare(condition)
    {
        let taken = if says { then } else { otherwise };
        *expression = std::mem::replace(&mut **taken, Expression::Bool(says));
    }
}

impl Copies {
    fn child(&mut self, child: Child<'_>) {
        match child {
            Child::Statement(statement) => parts(statement, &mut |child| self.child(child)),
            Child::Statements(statements) => {
                for statement in statements {
                    parts(statement, &mut |child| self.child(child));
                }
            }
            child => each_child(child, &mut |expression| self.expression(expression)),
        }
    }

    fn expression(&mut self, expression: &mut Expression) {
        children(expression, &mut |child| self.child(child));
        if let Expression::Call(called, arguments) = expression
            && let Some(copy) = self.copy(*called, arguments)
        {
            *called = copy;
        }
    }

    /// The function without the branches that the arguments say are not taken.
    fn copy(&mut self, called: FunctionId, arguments: &[Expression]) -> Option<FunctionId> {
        let told = |local: &Local| match arguments.get(local.0).map(bare) {
            Some(Expression::Bool(says)) => Some((*local, *says)),
            _ => None,
        };
        let told: Told = self.asks[called.0].iter().filter_map(told).collect();
        if told.is_empty() {
            return None;
        }
        if let Some(copy) = self.made.get(&(called.0, told.clone())) {
            return Some(*copy);
        }
        let mut copy = self.functions[called.0].clone();
        block(&mut copy.body, &told);
        let made = FunctionId(self.functions.len());
        self.asks.push(asks(&copy));
        self.functions.push(copy);
        self.made.insert((called.0, told), made);

        Some(made)
    }
}
