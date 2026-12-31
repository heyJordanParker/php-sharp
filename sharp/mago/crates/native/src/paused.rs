//! Writes the body of a method with `yield` into the loop that reads its values.
//!
//! `for (const line of this.lines(text))` runs a paused body from one `yield` to the next, so each value costs a stop and
//! a start. Where the loop is the only one that reads the body, the loop's turn can stand where the body has its `yield`,
//! as a turn of a C# loop does once its compiler inlines the iterator. A `break` of the turn then leaves the body, whose
//! `finally` blocks run as they do where a paused body is let go.

use mago_hash::HashMap;

use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Inline;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk::Child;
use crate::walk::Node;
use crate::walk::blocks;
use crate::walk::children;
use crate::walk::each_in;
use crate::walk::parts;

/// How many statements and expressions one turn and one body may have, so that what is written more than once stays
/// small, and how deep bodies are written into each other.
const LARGEST: usize = 2000;
const DEEP: usize = 6;

/// How many functions are copied for the paused bodies they are given.
const COPIES: usize = 4096;

/// A paused body that a call gives a function, as the calls that make it: `rows.filter(…).map(…)` is a call given
/// another. The leaves are what the calls take besides.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Source {
    Given,
    Made(FunctionId, Vec<Source>),
}

/// Has each function that reads a paused body it is given make that body itself, once for each body a call gives it.
/// `rows.filter(…).toList()` is then a function that takes the rows and the lambda, and its loop is the only one that
/// reads the body.
pub(crate) fn source(program: &mut Program) {
    if program.classes.iter().any(|class| class.destructs) {
        return;
    }
    let mut copies = HashMap::default();
    let mut at = 0;
    while at < program.functions.len() {
        let mut body = std::mem::take(&mut program.functions[at].body);
        for statement in &mut body {
            sourced(Child::Statement(statement), &mut program.functions, &mut copies);
        }
        program.functions[at].body = body;
        at += 1;
    }
}

type Copies = HashMap<(FunctionId, Vec<Source>), FunctionId>;

fn sourced(child: Child<'_>, functions: &mut Vec<Function>, copies: &mut Copies) {
    match child {
        Child::Expression(expression) => {
            children(expression, &mut |child| sourced(child, functions, copies));
            let Expression::Call(called, arguments) = expression else {
                return;
            };
            if functions[called.0].yields.is_some() || functions[called.0].asynchronous {
                return;
            }
            let mut sources = Vec::with_capacity(arguments.len());
            for (at, argument) in arguments.iter().enumerate() {
                let source = source_of(argument, functions);
                let is_read = source != Source::Given
                    && uses(&functions[called.0].body, Local(at)) == 1
                    && read_once(&mut functions[called.0].body, Local(at)).is_some();
                sources.push(if is_read { source } else { Source::Given });
            }
            if sources.iter().all(|source| *source == Source::Given) {
                return;
            }
            let key = (*called, sources);
            let copy = match copies.get(&key) {
                Some(copy) => *copy,
                None if copies.len() >= COPIES => return,
                None => {
                    let copy = FunctionId(functions.len());
                    let function = making(&functions[called.0], &key.1, functions);
                    functions.push(function);
                    copies.insert(key.clone(), copy);
                    copy
                }
            };
            let mut taken = Vec::new();
            for (argument, source) in std::mem::take(arguments).into_iter().zip(&key.1) {
                leaves(argument, source, &mut taken);
            }
            (*called, *arguments) = (copy, taken);
        }
        Child::Statement(statement) => parts(statement, &mut |child| sourced(child, functions, copies)),
        Child::Statements(statements) => {
            for statement in statements {
                sourced(Child::Statement(statement), functions, copies);
            }
        }
        Child::Place(Place::Field(object, ..)) => sourced(Child::Expression(object), functions, copies),
        Child::Place(Place::Element(outer, index)) => {
            sourced(Child::Place(outer), functions, copies);
            sourced(Child::Expression(index), functions, copies);
        }
        Child::Place(Place::Local(_)) => {}
    }
}

fn source_of(value: &Expression, functions: &[Function]) -> Source {
    let Expression::Call(called, given) = bare(value) else {
        return Source::Given;
    };
    let makes = &functions[called.0];
    if makes.yields.is_none() || makes.asynchronous || makes.parameters != given.len() {
        return Source::Given;
    }

    Source::Made(*called, given.iter().map(|value| source_of(value, functions)).collect())
}

/// What the calls that make the body take, in the order they are worked out.
fn leaves(value: Expression, source: &Source, taken: &mut Vec<Expression>) {
    match (value, source) {
        (Expression::At(_, value), Source::Made(..)) => leaves(*value, source, taken),
        (Expression::Call(_, given), Source::Made(_, sources)) => {
            for (value, source) in given.into_iter().zip(sources) {
                leaves(value, source, taken);
            }
        }
        (value, _) => taken.push(value),
    }
}

/// The function that takes what makes its paused bodies, and makes them where it reads them.
fn making(function: &Function, sources: &[Source], functions: &[Function]) -> Function {
    let mut made = function.clone();
    let mut kinds = Vec::new();
    let mut names = Vec::with_capacity(function.locals.len());
    let mut calls = Vec::new();
    for (at, source) in sources.iter().enumerate() {
        if *source == Source::Given {
            names.push(Local(kinds.len()));
            kinds.push(function.locals[at]);
        } else {
            // No local has a name past all of them, so it stands for the parameter that goes.
            let gone = Local(usize::MAX - at);
            names.push(gone);
            calls.push((gone, call(source, Type::Async, functions, &mut kinds)));
        }
    }
    made.parameters = kinds.len();
    for kind in &function.locals[function.parameters..] {
        names.push(Local(kinds.len()));
        kinds.push(*kind);
    }
    made.locals = kinds;
    for statement in &mut made.body {
        renamed(Child::Statement(statement), &|local| names[local.0]);
    }
    for (parameter, call) in calls {
        if let Some(place) = read_once(&mut made.body, parameter) {
            *place = call;
        }
    }

    made
}

/// The call that makes the body, of parameters added to `kinds`.
fn call(source: &Source, kind: Type, functions: &[Function], kinds: &mut Vec<Type>) -> Expression {
    match source {
        Source::Given => {
            kinds.push(kind);

            Expression::Local(Local(kinds.len() - 1))
        }
        Source::Made(makes, given) => {
            let taken = given.iter().zip(&functions[makes.0].locals);

            Expression::Call(*makes, taken.map(|(source, kind)| call(source, *kind, functions, kinds)).collect())
        }
    }
}

/// Writes the body of each paused call that one loop reads into the loop.
pub(crate) fn unpause(program: &mut Program) {
    // A body that is let go lets go of its locals, which a `__destruct` tells.
    if program.classes.iter().any(|class| class.destructs) {
        return;
    }
    let paused: Vec<Option<Function>> = program
        .functions
        .iter()
        .map(|function| (function.yields.is_some() && can_be_written(function)).then(|| function.clone()))
        .collect();
    if paused.iter().all(Option::is_none) {
        return;
    }
    for function in &mut program.functions {
        let mut locals = std::mem::take(&mut function.locals);
        loops(&mut function.body, &mut locals, &paused, &mut Vec::new());
        function.locals = locals;
    }
}

/// Whether the turns of a loop can stand at the body's `yield`s: a throw of a turn must reach none of its `catch`es.
fn can_be_written(function: &Function) -> bool {
    let mut found = 0;
    each_in(&function.body, &mut |node| found += usize::from(matches!(node, Node::Statement(Statement::Yield(_)))));
    let mut body = function.body.clone();
    let mut allowed = !function.asynchronous && size(&function.body) <= LARGEST && each_yield(&mut body) == found;
    each_in(&function.body, &mut |node| {
        allowed &= match node {
            Node::Statement(Statement::Try { body, catches, finally }) => {
                (catches.is_empty() || !gives(body)) && !gives(finally) && !catches.iter().any(|held| gives(&held.body))
            }
            Node::Statement(
                Statement::Return(Some(_))
                | Statement::Frame(..)
                | Statement::Reframe(_)
                | Statement::Label(_)
                | Statement::Goto(_)
                | Statement::Global(_),
            )
            | Node::Expression(Expression::Address(_)) => false,
            _ => true,
        }
    });

    allowed
}

/// How many `yield`s stand as statements of the body, and in no expression.
fn each_yield(statements: &mut Vec<Statement>) -> usize {
    let mut found = statements.iter().filter(|statement| matches!(statement, Statement::Yield(_))).count();
    for statement in statements {
        blocks(statement, &mut |statements| found += each_yield(statements));
    }

    found
}

fn gives(statements: &[Statement]) -> bool {
    let mut gives = false;
    each_in(statements, &mut |node| gives |= matches!(node, Node::Statement(Statement::Yield(_))));

    gives
}

fn size(statements: &[Statement]) -> usize {
    let mut size = 0;
    each_in(statements, &mut |_| size += 1);

    size
}

/// Writes the bodies into the loops of the statements. `within` holds the functions whose bodies these are of.
fn loops(
    statements: &mut Vec<Statement>,
    locals: &mut Vec<Type>,
    paused: &[Option<Function>],
    within: &mut Vec<usize>,
) {
    for statement in statements.iter_mut() {
        blocks(statement, &mut |statements| loops(statements, locals, paused, within));
    }
    let mut at = 0;
    while at + 1 < statements.len() {
        let Some(written) = written(&statements[at], &statements[at + 1], locals, paused, within) else {
            at += 1;
            continue;
        };
        let count = written.len();
        statements.splice(at..at + 2, written);
        at += count;
    }
}

/// `body = call(…); try { for each value of body … } finally { body = null }` with the called body in the loop's place.
fn written(
    set: &Statement,
    reads: &Statement,
    locals: &mut Vec<Type>,
    paused: &[Option<Function>],
    within: &mut Vec<usize>,
) -> Option<Vec<Statement>> {
    let Statement::Set(held, value) = set else {
        return None;
    };
    let Expression::Call(called, arguments) = bare(value) else {
        return None;
    };
    let function = paused[called.0].as_ref()?;
    if within.contains(&called.0) || within.len() >= DEEP || arguments.len() != function.parameters {
        return None;
    }
    let turn = turn(reads, *held)?;
    let mut yields = 0;
    each_in(&function.body, &mut |node| yields += usize::from(matches!(node, Node::Statement(Statement::Yield(_)))));
    if yields > 1 && size(turn) * yields > LARGEST {
        return None;
    }

    let first = locals.len();
    locals.extend(function.locals.iter().copied());
    let own = |local: Local| Local(first + local.0);
    let mut body = function.body.clone();
    for statement in &mut body {
        renamed(Child::Statement(statement), &own);
    }
    let mut all = Vec::new();
    for (at, argument) in arguments.iter().enumerate() {
        let parameter = own(Local(at));
        // A paused body that this one alone reads is made where it is read, of what it was given here.
        if uses(&body, parameter) == 1
            && let Some(place) = read_once(&mut body, parameter)
            && let Some(made) = made_later(argument, locals, paused, &mut all)
        {
            *place = made;
            continue;
        }
        all.push(Statement::Set(parameter, argument.clone()));
    }
    within.push(called.0);
    loops(&mut body, locals, paused, within);
    within.pop();

    let current = Local(locals.len());
    locals.push(function.yields?);
    let mut turn = turn.to_vec();
    for statement in &mut turn {
        reads_local(Child::Statement(statement), *held, current);
    }
    let (mut leaves, mut goes_on) = (false, false);
    each_jump(&mut turn, 0, &mut |statement, depth| match statement {
        Statement::Break(out) => leaves |= *out == depth,
        Statement::Continue(out) => goes_on |= *out == depth,
        _ => {}
    });
    each_jump(&mut body, 0, &mut |statement, _| leaves |= matches!(statement, Statement::Return(_)));
    let jumps = Jumps { leaves, goes_on };
    jumps.returns(&mut body, 0);
    jumps.yields(&mut body, 0, current, &turn);
    all.push(Statement::Inline(Inline::Enter(*called)));
    if leaves {
        body.push(Statement::Break(0));
        all.push(once(body));
    } else {
        all.append(&mut body);
    }
    all.push(Statement::Inline(Inline::Leave));

    Some(all)
}

/// The call that makes a paused body, for a place after `before`, which works out what it is given. What is given may be
/// made by such a call too.
fn made_later(
    value: &Expression,
    locals: &mut Vec<Type>,
    paused: &[Option<Function>],
    before: &mut Vec<Statement>,
) -> Option<Expression> {
    let Expression::Call(called, given) = bare(value) else {
        return None;
    };
    let makes = paused[called.0].as_ref().filter(|makes| makes.parameters == given.len())?;
    let mut taken = Vec::with_capacity(given.len());
    for (value, kind) in given.iter().zip(&makes.locals) {
        taken.push(made_later(value, locals, paused, before).unwrap_or_else(|| {
            let kept = Local(locals.len());
            locals.push(*kind);
            before.push(Statement::Set(kept, value.clone()));

            Expression::Local(kept)
        }));
    }

    Some(Expression::Call(*called, taken))
}

/// The turn of the loop that reads the paused body the local holds, where the loop alone reads it.
fn turn(reads: &Statement, held: Local) -> Option<&[Statement]> {
    let Statement::Try { body, catches, finally } = reads else {
        return None;
    };
    let [Statement::Start(started), Statement::Loop { condition, body: turn, step, test_first: true }] =
        body.as_slice()
    else {
        return None;
    };
    let is_whole = *started == held
        && *condition == Expression::Valid(held)
        && step.as_slice() == [Statement::Resume(held)]
        && catches.is_empty()
        && finally.as_slice() == [Statement::Set(held, Expression::Null(Type::Async))];
    let mut is_alone = true;
    each_in(turn, &mut |node| {
        is_alone &= match node {
            Node::Expression(
                Expression::Local(local)
                | Expression::Valid(local)
                | Expression::Assign(local, _)
                | Expression::Replace(local, _)
                | Expression::Address(local),
            )
            | Node::Statement(Statement::Set(local, _) | Statement::Start(local) | Statement::Resume(local)) => {
                *local != held
            }
            Node::Statement(Statement::Label(_) | Statement::Goto(_)) => false,
            _ => true,
        }
    });

    (is_whole && is_alone).then_some(turn)
}

/// How often the statements name the local.
fn uses(statements: &[Statement], local: Local) -> usize {
    let mut uses = 0;
    each_in(statements, &mut |node| {
        uses += usize::from(match node {
            Node::Expression(
                Expression::Local(named)
                | Expression::Valid(named)
                | Expression::Current(named, _)
                | Expression::Assign(named, _)
                | Expression::Replace(named, _)
                | Expression::Address(named),
            )
            | Node::Statement(Statement::Set(named, _) | Statement::Start(named) | Statement::Resume(named)) => {
                *named == local
            }
            _ => false,
        });
    });

    uses
}

/// Where the statements give another local the paused body the parameter holds, for a loop to read. They do so once at
/// most: that is in none of their own loops.
fn read_once(statements: &mut [Statement], parameter: Local) -> Option<&mut Expression> {
    statements.iter_mut().find_map(|statement| match statement {
        Statement::Set(_, value) if *bare(value) == Expression::Local(parameter) => Some(value),
        Statement::If { then, otherwise, .. } => read_once(then, parameter).or_else(|| read_once(otherwise, parameter)),
        _ => None,
    })
}

fn bare(mut expression: &Expression) -> &Expression {
    while let Expression::At(_, inner) = expression {
        expression = inner;
    }

    expression
}

/// The statements, run once as a loop that a `break` leaves.
fn once(body: Vec<Statement>) -> Statement {
    Statement::Loop { condition: Expression::Bool(true), body, step: Vec::new(), test_first: true }
}

/// Which jumps of the turn and the body need a loop of their own to leave.
#[derive(Clone, Copy)]
struct Jumps {
    /// A `break` of the turn or a `return` of the body, which leave the body.
    leaves: bool,
    /// A `continue` of the turn, which leaves the turn.
    goes_on: bool,
}

impl Jumps {
    /// Has each `return` of the body leave the body, from inside `depth` of its loops.
    fn returns(self, body: &mut [Statement], depth: usize) {
        each_jump(body, depth, &mut |statement, depth| {
            if matches!(statement, Statement::Return(None)) {
                *statement = Statement::Break(depth);
            }
        });
    }

    /// Puts the turn at each `yield` of the body, which stands inside `depth` of its loops.
    fn yields(self, statements: &mut Vec<Statement>, depth: usize, current: Local, turn: &[Statement]) {
        let mut all = Vec::with_capacity(statements.len());
        for mut statement in std::mem::take(statements) {
            let Statement::Yield(value) = statement else {
                let inside = usize::from(matches!(statement, Statement::Loop { .. } | Statement::ForEach { .. }));
                blocks(&mut statement, &mut |statements| self.yields(statements, depth + inside, current, turn));
                all.push(statement);
                continue;
            };
            let mut turn = turn.to_vec();
            each_jump(&mut turn, 0, &mut |statement, inner| match statement {
                Statement::Break(out) if *out == inner => *out += depth + usize::from(self.goes_on),
                Statement::Continue(out) if *out == inner => *statement = Statement::Break(inner),
                // The loop that read the body is gone, and the body's own loops and what they are left by came.
                Statement::Break(out) | Statement::Continue(out) if *out > inner => {
                    *out = *out - 1 + depth + usize::from(self.goes_on) + usize::from(self.leaves);
                }
                _ => {}
            });
            all.push(Statement::Set(current, value));
            all.push(Statement::Inline(Inline::Leave));
            if self.goes_on {
                turn.push(Statement::Break(0));
                all.push(once(turn));
            } else {
                all.append(&mut turn);
            }
            all.push(Statement::Inline(Inline::Return));
        }
        *statements = all;
    }
}

/// Calls `found` on each statement, at any depth, with how many loops it is in.
fn each_jump(statements: &mut [Statement], depth: usize, found: &mut dyn FnMut(&mut Statement, usize)) {
    for statement in statements {
        jump_in(Child::Statement(statement), depth, found);
    }
}

fn jump_in(child: Child<'_>, depth: usize, found: &mut dyn FnMut(&mut Statement, usize)) {
    match child {
        Child::Statement(statement) => {
            let inside = depth + usize::from(matches!(statement, Statement::Loop { .. } | Statement::ForEach { .. }));
            parts(statement, &mut |child| jump_in(child, inside, found));
            found(statement, depth);
        }
        Child::Statements(statements) => each_jump(statements, depth, found),
        Child::Expression(expression) => children(expression, &mut |child| jump_in(child, depth, found)),
        Child::Place(Place::Field(object, ..)) => jump_in(Child::Expression(object), depth, found),
        Child::Place(Place::Element(outer, index)) => {
            jump_in(Child::Place(outer), depth, found);
            jump_in(Child::Expression(index), depth, found);
        }
        Child::Place(Place::Local(_)) => {}
    }
}

/// Reads the value the paused body stood at from the local that has it now.
fn reads_local(child: Child<'_>, held: Local, current: Local) {
    match child {
        Child::Expression(expression) => {
            if matches!(expression, Expression::Current(local, _) if *local == held) {
                *expression = Expression::Local(current);
            }
            children(expression, &mut |child| reads_local(child, held, current));
        }
        Child::Statement(statement) => parts(statement, &mut |child| reads_local(child, held, current)),
        Child::Statements(statements) => {
            for statement in statements {
                parts(statement, &mut |child| reads_local(child, held, current));
            }
        }
        Child::Place(Place::Field(object, ..)) => reads_local(Child::Expression(object), held, current),
        Child::Place(Place::Element(outer, index)) => {
            reads_local(Child::Place(outer), held, current);
            reads_local(Child::Expression(index), held, current);
        }
        Child::Place(Place::Local(_)) => {}
    }
}

/// Gives each local its new name.
pub(crate) fn renamed(child: Child<'_>, name: &dyn Fn(Local) -> Local) {
    match child {
        Child::Expression(expression) => {
            match expression {
                Expression::Local(local)
                | Expression::Assign(local, _)
                | Expression::Replace(local, _)
                | Expression::Address(local)
                | Expression::Valid(local)
                | Expression::Current(local, _) => *local = name(*local),
                Expression::Parsed(_, _, one, other) => (*one, *other) = (name(*one), name(*other)),
                _ => {}
            }
            children(expression, &mut |child| renamed(child, name));
        }
        Child::Place(Place::Local(local)) => *local = name(*local),
        Child::Place(Place::Field(object, ..)) => renamed(Child::Expression(object), name),
        Child::Place(Place::Element(outer, index)) => {
            renamed(Child::Place(outer), name);
            renamed(Child::Expression(index), name);
        }
        Child::Statement(statement) => {
            match statement {
                Statement::Set(local, _) | Statement::Start(local) | Statement::Resume(local) => *local = name(*local),
                Statement::ForEach { array, key, value, .. } => {
                    (*array, *value) = (name(*array), name(*value));
                    *key = key.map(name);
                }
                Statement::Try { catches, .. } => {
                    for caught in catches {
                        caught.local = caught.local.map(name);
                    }
                }
                _ => {}
            }
            parts(statement, &mut |child| renamed(child, name));
        }
        Child::Statements(statements) => {
            for statement in statements {
                renamed(Child::Statement(statement), name);
            }
        }
    }
}
