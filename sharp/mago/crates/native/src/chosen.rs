//! Adds to a text in each branch the part that the branch chooses.
//!
//! `html += this.escape(letter)` calls a function that gives the letter or `"&amp;"`, and `row += isLast ? "\n" : ","`
//! chooses one of two. Written as it stands, the program picks one text, counts one holder more of it, reads how long it
//! is and adds it. So the function's branches stand in the caller, and each one adds its own part, whose length a literal
//! says.

use mago_hash::HashMap;

use crate::joined::put;
use crate::llvm::borrow::changed_by;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Inline;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Site;
use crate::mir::Statement;
use crate::mir::Type;
use crate::paused::renamed;
use crate::walk::Child;
use crate::walk::Node;
use crate::walk::blocks;
use crate::walk::each;
use crate::walk::each_in;

/// The most expressions in a function that stands in its callers, the most parts to choose from, and how deep one such
/// function stands in another.
const COPIED: usize = 120;
const PARTS: usize = 12;
const DEEP: usize = 3;

pub(crate) fn branch(program: &mut Program) {
    // A destructor would run as the caller ends, and not as the function does.
    if program.classes.iter().any(|class| class.destructs) {
        return;
    }
    let choosers: HashMap<usize, Function> = program
        .functions
        .iter()
        .enumerate()
        .filter(|(index, function)| chooses(*index, function))
        .map(|(index, function)| (index, function.clone()))
        .collect();
    for function in &mut program.functions {
        if !function.asynchronous && function.yields.is_none() {
            let mut locals = std::mem::take(&mut function.locals);
            block(&mut function.body, &mut locals, &choosers, 0);
            function.locals = locals;
        }
    }
}

/// Whether the function gives one of a few texts, and is short.
fn chooses(index: usize, function: &Function) -> bool {
    if function.returns != Some(Type::Text) || function.asynchronous || function.yields.is_some() {
        return false;
    }
    let (mut size, mut is_plain) = (0, true);
    each_in(&function.body, &mut |node| {
        size += 1;
        is_plain &= !matches!(
            node,
            Node::Expression(Expression::Address(_) | Expression::Leave(..))
                | Node::Statement(Statement::Try { .. } | Statement::Label(_) | Statement::Goto(..))
        ) && !matches!(node, Node::Expression(Expression::Call(called, _)) if called.0 == index);
    });
    let mut parts = 0;

    size <= COPIED
        && is_plain
        && added(&function.body, &mut |_| {
            parts += 1;

            Vec::new()
        })
        .is_some()
        && (2..=PARTS).contains(&parts)
}

fn block(statements: &mut Vec<Statement>, locals: &mut Vec<Type>, choosers: &HashMap<usize, Function>, deep: usize) {
    let mut index = 0;
    while index < statements.len() {
        if let Some(mut branches) =
            Addition::of(&statements[index], locals).and_then(|addition| addition.branches(locals, choosers, deep))
        {
            block(&mut branches, locals, choosers, deep + 1);
            let count = branches.len();
            statements.splice(index..=index, branches);
            index += count;
            continue;
        }
        blocks(&mut statements[index], &mut |statements| block(statements, locals, choosers, deep));
        index += 1;
    }
}

/// `text += part`, of a local.
struct Addition<'body> {
    text: Local,
    part: &'body Expression,
    /// Where the source writes it.
    sites: Vec<&'body Site>,
    /// Where the part is called.
    called: Vec<&'body Site>,
}

fn placed<'body>(mut expression: &'body Expression, sites: &mut Vec<&'body Site>) -> &'body Expression {
    while let Expression::At(site, inner) = expression {
        sites.push(site);
        expression = inner;
    }

    expression
}

fn at(sites: &[&Site], value: Expression) -> Expression {
    sites.iter().rev().fold(value, |value, site| Expression::At((*site).clone(), Box::new(value)))
}

impl<'body> Addition<'body> {
    fn of(statement: &'body Statement, locals: &[Type]) -> Option<Self> {
        let mut sites = Vec::new();
        let (text, value) = match statement {
            Statement::Set(local, value) => (*local, value),
            Statement::Evaluate(value) => match placed(value, &mut sites) {
                Expression::Assign(local, value) => (*local, &**value),
                _ => return None,
            },
            _ => return None,
        };
        let Expression::Join(parts) = placed(value, &mut sites) else {
            return None;
        };
        let [first, part] = parts.as_slice() else {
            return None;
        };
        if locals[text.0] != Type::Text || *placed(first, &mut Vec::new()) != Expression::Local(text) {
            return None;
        }
        let mut called = Vec::new();
        let part = placed(part, &mut called);

        Some(Self { text, part, sites, called })
    }

    /// Adds the value to the text.
    fn add(&self, value: Expression) -> Statement {
        let joined = Expression::Join(vec![Expression::Local(self.text), value]);

        Statement::Evaluate(at(&self.sites, Expression::Assign(self.text, Box::new(joined))))
    }

    /// The branches that each add one part, where the part is one of some.
    fn branches(
        &self,
        locals: &mut Vec<Type>,
        choosers: &HashMap<usize, Function>,
        deep: usize,
    ) -> Option<Vec<Statement>> {
        match self.part {
            Expression::Conditional(condition, one, other) if !is_default(condition) => Some(vec![Statement::If {
                condition: at(&self.called, (**condition).clone()),
                then: vec![self.add((**one).clone())],
                otherwise: vec![self.add((**other).clone())],
            }]),
            Expression::Then(first, value) => {
                let first = Statement::Evaluate(at(&self.called, (**first).clone()));

                Some(vec![first, self.add((**value).clone())])
            }
            Expression::Call(function, arguments) if deep < DEEP => {
                let chooser = choosers.get(&function.0)?;

                self.within(*function, chooser, arguments, locals)
            }
            _ => None,
        }
    }

    /// The body of the function as the caller writes it, which adds what it gives.
    fn within(
        &self,
        function: FunctionId,
        chooser: &Function,
        arguments: &[Expression],
        locals: &mut Vec<Type>,
    ) -> Option<Vec<Statement>> {
        let first = locals.len();
        let mut changed = Vec::new();
        each_in(&chooser.body, &mut |node| changed_by(node, &mut |local| changed.push(local.0)));
        let (mut before, mut given) = (Vec::new(), HashMap::default());
        for (index, argument) in arguments.iter().enumerate() {
            let parameter = Local(first + index);
            if is_plain(argument) && !reads(argument, self.text) && !changed.contains(&index) {
                given.insert(parameter, argument.clone());
            } else {
                before.push(Statement::Set(parameter, argument.clone()));
            }
        }
        before.push(Statement::Inline(Inline::Enter(function)));
        let entered = Expression::Around(before, Box::new(Expression::Int(0)), Vec::new());
        let mut body = chooser.body.clone();
        renamed(Child::Statements(&mut body), &|local| Local(first + local.0));
        put(Child::Statements(&mut body), &given);
        let mut branches = vec![Statement::Evaluate(at(&self.called, entered))];
        branches.extend(added(&body, &mut |value| vec![self.add(value.clone())])?);
        branches.push(Statement::Inline(Inline::Leave));
        locals.extend_from_slice(&chooser.locals);

        Some(branches)
    }
}

/// The statements with what `add` writes in the place of each `return`, where each of them ends one of its branches.
fn added(statements: &[Statement], add: &mut dyn FnMut(&Expression) -> Vec<Statement>) -> Option<Vec<Statement>> {
    let mut made = Vec::new();
    for (index, statement) in statements.iter().enumerate() {
        let mut returns = false;
        each_in(std::slice::from_ref(statement), &mut |node| {
            returns |= matches!(node, Node::Statement(Statement::Return(_)));
        });
        match statement {
            Statement::Return(Some(value)) => {
                made.extend(add(value));

                return Some(made);
            }
            Statement::If { condition, then, otherwise } if returns => {
                // What follows runs in the one branch that goes on.
                let rest = &statements[index + 1..];
                let mut with_rest = |branch: &[Statement]| match branch.last() {
                    Some(Statement::Return(_)) => added(branch, add),
                    _ => added(&[branch, rest].concat(), add),
                };
                let is_over = |branch: &[Statement]| matches!(branch.last(), Some(Statement::Return(_)));
                if !is_over(then) && !is_over(otherwise) {
                    return None;
                }
                let (then, otherwise) = (with_rest(then)?, with_rest(otherwise)?);
                made.push(Statement::If { condition: condition.clone(), then, otherwise });

                return Some(made);
            }
            _ if returns => return None,
            _ => made.push(statement.clone()),
        }
    }

    None
}

/// Whether the condition is that of a `??` or of a check, whose value other passes know.
fn is_default(condition: &Expression) -> bool {
    match condition {
        Expression::At(_, condition) => is_default(condition),
        Expression::IsNull(_) | Expression::Runtime("sharp_text_has_range" | "sharp_text_has_piece", ..) => true,
        _ => false,
    }
}

fn reads(expression: &Expression, local: Local) -> bool {
    let mut found = false;
    each(expression, &mut |node| found |= matches!(node, Node::Expression(Expression::Local(read)) if *read == local));

    found
}

/// Whether the argument only reads locals, so it is the same wherever the function reads it.
fn is_plain(argument: &Expression) -> bool {
    match argument {
        Expression::Local(_)
        | Expression::Int(_)
        | Expression::Bool(_)
        | Expression::Text(_)
        | Expression::Null(_)
        | Expression::Case(..) => true,
        Expression::At(_, value) => is_plain(value),
        Expression::Runtime("sharp_text_of_character" | "sharp_text_part", _, taken) => taken.iter().all(is_plain),
        _ => false,
    }
}
