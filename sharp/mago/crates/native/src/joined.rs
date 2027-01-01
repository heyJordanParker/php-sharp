//! Joins the parts that a function would join to a text of its own right into the text its caller makes.
//!
//! `` `${date} ${clock(seconds)}` `` calls two functions that each put a text together, which the caller copies and lets
//! go of at once. So the parts of such a function stand among the parts of its caller, where each is written once.

use mago_hash::HashMap;

use crate::llvm::borrow::changed_by;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Inline;
use crate::mir::Local;
use crate::mir::Part;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::paused::renamed;
use crate::walk::Child;
use crate::walk::Node;
use crate::walk::children;
use crate::walk::each_child;
use crate::walk::each_in;
use crate::walk::parts;

/// What gives a text with entities for the characters that HTML reads as its own, which is written in place as a part.
pub(crate) const ESCAPE: &str = "sharp_html_escape";

/// The most expressions in a function whose parts its callers take, and the most parts of one text.
const COPIED: usize = 320;
const PARTS: usize = 48;

/// What a function that puts a text together does.
#[derive(Clone)]
struct Pieces {
    parameters: usize,
    locals: Vec<Type>,
    /// What it works out first, each in a local.
    sets: Vec<(Local, Expression)>,
    parts: Vec<Expression>,
}

struct Joins {
    functions: Vec<Function>,
    /// The parts of each function that was looked at, where it is one that puts a text together.
    pieces: HashMap<usize, Option<Pieces>>,
}

pub(crate) fn join(program: &mut Program) {
    // A destructor would run as the caller ends, and not as the function does.
    if program.classes.iter().any(|class| class.destructs) {
        return;
    }
    let mut joins = Joins { functions: std::mem::take(&mut program.functions), pieces: HashMap::default() };
    for function in 0..joins.functions.len() {
        joins.look(function);
    }
    program.functions = joins.functions;
}

impl Joins {
    /// Has the function take the parts of those it calls, once they did the same, and keeps its own.
    fn look(&mut self, function: usize) {
        if self.pieces.contains_key(&function) {
            return;
        }
        // A function that calls itself has no parts while they are looked for.
        self.pieces.insert(function, None);
        let mut called = Vec::new();
        each_in(&self.functions[function].body, &mut |node| {
            if let Node::Expression(Expression::Call(function, _)) = node {
                called.push(function.0);
            }
        });
        for called in called {
            self.look(called);
        }
        let mut body = std::mem::take(&mut self.functions[function].body);
        let mut locals = std::mem::take(&mut self.functions[function].locals);
        for statement in &mut body {
            self.statement(statement, &mut locals);
        }
        self.functions[function].body = body;
        self.functions[function].locals = locals;
        let pieces = pieces(&self.functions[function]);
        self.pieces.insert(function, pieces);
    }

    fn statement(&self, statement: &mut Statement, locals: &mut Vec<Type>) {
        parts(statement, &mut |child| self.child(child, locals));
        let (Statement::Write(written) | Statement::WriteLine(written) | Statement::Respond(written)) = statement
        else {
            return;
        };
        let mut all = Vec::with_capacity(written.len());
        for part in std::mem::take(written) {
            let Part::Value(value) = part else {
                all.push(part);
                continue;
            };
            let mut found = Vec::new();
            self.spread(value, locals, &mut found);
            all.extend(found.into_iter().map(|part| match part {
                Expression::Text(text) => Part::Text(text),
                Expression::IntToText(number) => Part::Int(*number),
                part => Part::Value(part),
            }));
        }
        *written = all;
    }

    fn child(&self, child: Child<'_>, locals: &mut Vec<Type>) {
        match child {
            Child::Statement(statement) => self.statement(statement, locals),
            Child::Statements(statements) => {
                for statement in statements {
                    self.statement(statement, locals);
                }
            }
            child => each_child(child, &mut |expression| {
                children(expression, &mut |child| self.child(child, locals));
                if let Expression::Join(joined) = expression {
                    let mut all = Vec::with_capacity(joined.len());
                    for part in std::mem::take(joined) {
                        self.spread(part, locals, &mut all);
                    }
                    *joined = all;
                }
            }),
        }
    }

    /// Adds the parts of the text to those before it: those it is joined from, or itself.
    fn spread(&self, text: Expression, locals: &mut Vec<Type>, all: &mut Vec<Expression>) {
        let mut sites = Vec::new();
        let mut value = text;
        while let Expression::At(site, inner) = value {
            sites.push(site);
            value = *inner;
        }
        let at = |part: Expression| {
            sites.iter().rev().fold(part, |mut part, site| {
                if !matches!(part, Expression::Text(_)) {
                    change(&mut part, |value| Expression::At(site.clone(), value));
                }

                part
            })
        };
        match value {
            Expression::Join(parts) => all.extend(parts.into_iter().map(at)),
            Expression::Call(function, arguments)
                if all.len() < PARTS
                    && let Some(Some(pieces)) = self.pieces.get(&function.0) =>
            {
                all.extend(pieces.written(function, arguments, locals).into_iter().map(at));
            }
            value => all.push(at(value)),
        }
    }
}

/// The parts of the text the function gives, where putting it together is all that it does.
fn pieces(function: &Function) -> Option<Pieces> {
    if function.returns != Some(Type::Text) || function.asynchronous || function.yields.is_some() {
        return None;
    }
    let mut size = 0;
    each_in(&function.body, &mut |_| size += 1);
    let (Statement::Return(Some(text)), sets) = function.body.split_last()? else {
        return None;
    };
    let sets = sets.iter().map(|statement| match statement {
        Statement::Set(local, value) if local.0 >= function.parameters => Some((*local, value.clone())),
        _ => None,
    });
    let sets = sets.collect::<Option<Vec<_>>>()?;
    let mut value = text;
    while let Expression::At(_, inner) = value {
        value = inner;
    }
    let parts = match value {
        Expression::Join(parts) => parts.clone(),
        Expression::Runtime("sharp_int_padded" | ESCAPE, ..) | Expression::IntToText(_) => vec![value.clone()],
        _ => return None,
    };
    let mut is_changed = false;
    each_in(&function.body, &mut |node| {
        changed_by(node, &mut |local| is_changed |= local.0 < function.parameters);
        is_changed |= matches!(node, Node::Expression(Expression::Address(_)));
    });

    (size <= COPIED && !is_changed && (1..=PARTS).contains(&parts.len())).then(|| Pieces {
        parameters: function.parameters,
        locals: function.locals.clone(),
        sets,
        parts,
    })
}

impl Pieces {
    /// The parts of the text a call with the arguments gives, whose locals the caller has too now.
    fn written(&self, function: FunctionId, arguments: Vec<Expression>, locals: &mut Vec<Type>) -> Vec<Expression> {
        let first = locals.len();
        locals.extend_from_slice(&self.locals);
        let name = |local: Local| Local(first + local.0);
        let (mut before, mut given) = (Vec::new(), HashMap::default());
        let are_plain = arguments.iter().all(is_plain);
        for (at, argument) in arguments.into_iter().enumerate().take(self.parameters) {
            if are_plain || is_literal(&argument) {
                given.insert(Local(first + at), argument);
            } else {
                before.push(Statement::Set(Local(first + at), argument));
            }
        }
        before.push(Statement::Inline(Inline::Enter(function)));
        for (local, value) in &self.sets {
            before.push(Statement::Set(name(*local), taken(value, &name, &given)));
        }
        let mut parts: Vec<Expression> = self.parts.iter().map(|part| taken(part, &name, &given)).collect();
        let is_worked_out = |part: &Expression| !matches!(part, Expression::Text(_));
        let starts = parts.iter().position(is_worked_out).unwrap_or_default();
        let ends = parts.iter().rposition(is_worked_out).unwrap_or_default();
        change(&mut parts[starts], |value| Expression::Around(before, value, Vec::new()));
        let leaves = vec![Statement::Inline(Inline::Leave)];
        change(&mut parts[ends], |value| Expression::Around(Vec::new(), value, leaves));

        parts
    }
}

/// Whether the argument is a local, or a literal, which any part can read again.
fn is_plain(argument: &Expression) -> bool {
    is_literal(argument) || matches!(argument, Expression::Local(_))
}

fn is_literal(argument: &Expression) -> bool {
    matches!(argument, Expression::Int(_) | Expression::Bool(_) | Expression::Text(_))
}

/// The expression of the function as the caller writes it.
fn taken(value: &Expression, name: &dyn Fn(Local) -> Local, given: &HashMap<Local, Expression>) -> Expression {
    let mut value = value.clone();
    renamed(Child::Expression(&mut value), name);
    if !given.is_empty() {
        put(Child::Expression(&mut value), given);
    }

    value
}

/// Puts each argument where the function reads its parameter.
pub(crate) fn put(child: Child<'_>, given: &HashMap<Local, Expression>) {
    each_child(child, &mut |expression| match expression {
        Expression::Local(local) if let Some(argument) = given.get(local) => *expression = argument.clone(),
        expression => children(expression, &mut |child| put(child, given)),
    });
}

/// Changes what the code has to work out for the part: the number that is written in place, or else the part.
fn change(part: &mut Expression, changed: impl FnOnce(Box<Expression>) -> Expression) {
    let change = |value: &mut Expression| {
        *value = changed(Box::new(std::mem::replace(value, Expression::Int(0))));
    };
    match part {
        Expression::IntToText(number) => change(number),
        Expression::Runtime("sharp_int_padded", _, taken) if matches!(taken[1], Expression::Int(_)) => {
            change(&mut taken[0]);
        }
        Expression::Runtime(ESCAPE, _, taken) => change(&mut taken[0]),
        part => change(part),
    }
}
