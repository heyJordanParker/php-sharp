//! Writes the body of a method with `yield` where a loop reads it, as Rust writes an iterator into the loop over it.
//!
//! A loop over a call of such a method makes a paused body, runs it to each `yield`, and lets go of it. Where nothing
//! else holds that body, the loop's turn stands in place of the `yield`, and no body is ever paused. A function that
//! takes an `Iterable` and reads it once is written again for a call that passes it such a call.

mod deep;

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use super::borrow::Node;
use super::borrow::each_in;
use super::borrow::without_site;
use super::runs_code;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::mir::Unary;
use crate::walk;
use crate::walk::Change;

/// The most parts a turn has that stands in place of more than one `yield`.
const SMALL: usize = 60;

/// The most parts of a method whose body stands in a loop.
const LARGEST: usize = 600;

/// How many functions that hand out what the next one gives are looked through.
const DEEPEST: usize = 4;

/// The most functions that are written again.
const MOST: usize = 500;

pub(super) fn with_sources(mut program: Program) -> Program {
    let opens = program.functions.iter().map(opens).collect();
    let mut sources = Sources {
        opens,
        seen: BTreeSet::new(),
        busy: BTreeSet::new(),
        destructs: program.classes.iter().any(|class| class.destructs),
        written: BTreeMap::new(),
        functions: std::mem::take(&mut program.functions),
    };
    if sources.opens.iter().any(|&opens| opens) {
        for id in 0..sources.functions.len() {
            sources.visit(id);
        }
    }
    program.functions = sources.functions;

    program
}

/// Whether the body can stand in a loop: it has a `yield`, and no `catch` and no `finally` that a throw of the loop's
/// turn would run.
fn opens(function: &Function) -> bool {
    function.yields.is_some() && !function.asynchronous && is_plain(&function.body) && yields_openly(&function.body)
}

fn yields_openly(statements: &[Statement]) -> bool {
    statements.iter().all(|statement| match statement {
        Statement::Try { body, catches, finally } => {
            let guards = !catches.is_empty() || runs_code(finally);

            (!guards || !has_yield(body))
                && yields_openly(body)
                && catches.iter().all(|catch| yields_openly(&catch.body))
                && yields_openly(finally)
        }
        Statement::If { then, otherwise, .. } => yields_openly(then) && yields_openly(otherwise),
        Statement::Loop { body, step, .. } => yields_openly(body) && !has_yield(step),
        _ => true,
    })
}

fn has_yield(statements: &[Statement]) -> bool {
    yields_in(statements) > 0
}

fn yields_in(statements: &[Statement]) -> usize {
    let mut yields = 0;
    each_in(statements, &mut |node| yields += usize::from(matches!(node, Node::Statement(Statement::Yield(_)))));

    yields
}

/// Whether the statements leave a loop or the function only as statements, and say no line a trace reads.
fn is_plain(statements: &[Statement]) -> bool {
    let mut plain = true;
    each_in(statements, &mut |node| {
        plain &= !matches!(
            node,
            Node::Expression(Expression::Leave(..) | Expression::Around(..))
                | Node::Statement(
                    Statement::Label(_)
                        | Statement::Goto(_)
                        | Statement::Global(_)
                        | Statement::ForEach { .. }
                        | Statement::Line(_)
                        | Statement::Instance
                        | Statement::Shown(_)
                        | Statement::Frame(..)
                        | Statement::Reframe(_)
                )
        );
    });

    plain
}

fn parts_in(statements: &[Statement]) -> usize {
    let mut parts = 0;
    each_in(statements, &mut |_| parts += 1);

    parts
}

/// The parts of a loop that reads what `each` holds, as the front end writes it.
struct Reading {
    each: Local,
    /// What has to hold before the body goes on, where the loop may stop before its end.
    guard: Option<Expression>,
    turn: Vec<Statement>,
}

/// The loop the statement is, where it reads the paused body in `each` and lets go of it.
fn reading(statement: &Statement) -> Option<Reading> {
    let Statement::Try { body, catches, finally } = statement else {
        return None;
    };
    let (true, [Statement::Set(each, Expression::Null(Type::Async))]) = (catches.is_empty(), finally.as_slice()) else {
        return None;
    };
    let [start, Statement::Loop { condition, body, step, test_first: true }] = body.as_slice() else {
        return None;
    };
    let [resume] = step.as_slice() else {
        return None;
    };
    let guard = match (start, resume, condition) {
        (Statement::Start(started), Statement::Resume(resumed), Expression::Valid(valid))
            if [started, resumed, valid] == [each; 3] =>
        {
            None
        }
        (
            Statement::If { condition: starts, then, otherwise },
            Statement::If { condition: again, then: goes, otherwise: stays },
            Expression::And(goes_on, valid),
        ) if then.as_slice() == [Statement::Start(*each)]
            && goes.as_slice() == [Statement::Resume(*each)]
            && otherwise.is_empty()
            && stays.is_empty()
            && **valid == Expression::Valid(*each)
            && starts == again
            && starts == goes_on.as_ref() =>
        {
            Some(starts.clone())
        }
        _ => return None,
    };
    let mut other = false;
    each_in(body, &mut |node| {
        other |= match node {
            Node::Expression(Expression::Local(local) | Expression::Valid(local) | Expression::Address(local))
            | Node::Statement(Statement::Start(local) | Statement::Resume(local) | Statement::Set(local, _)) => {
                local == each
            }
            _ => false,
        };
    });

    (!other && is_plain(body)).then(|| Reading { each: *each, guard, turn: body.clone() })
}

/// The place of the loop that reads `each`, past statements that only set other locals.
fn reader(statements: &[Statement], each: Local) -> Option<usize> {
    let place =
        statements.iter().position(|statement| !matches!(statement, Statement::Set(local, _) if *local != each))?;
    let mut read = false;
    each_in(statements.get(..place)?, &mut |node| {
        read |= matches!(node, Node::Expression(Expression::Local(local)) if *local == each);
    });

    (!read && reading(statements.get(place)?)?.each == each).then_some(place)
}

/// The local that takes the parameter where the function does nothing with it but read it once, in no loop.
fn read_once(function: &Function, parameter: usize) -> bool {
    if parameter >= function.parameters || !is_plain(&function.body) {
        return false;
    }
    let mut named = 0usize;
    let mut body = function.body.clone();
    walk::statements(&mut body, &mut Named(Local(parameter), &mut named));

    named == 1
        && function.body.iter().enumerate().any(|(at, statement)| match statement {
            Statement::Set(each, value) => {
                without_site(value) == &Expression::Local(Local(parameter))
                    && function.body.get(at + 1..).is_some_and(|rest| reader(rest, *each).is_some())
            }
            _ => false,
        })
}

/// Counts the places that name the local.
struct Named<'count>(Local, &'count mut usize);

impl Change for Named<'_> {
    fn local(&mut self, local: &mut Local) {
        *self.1 += usize::from(*local == self.0);
    }
}

/// Gives each local another number.
struct Moved<'numbers>(&'numbers [Local]);

impl Change for Moved<'_> {
    fn local(&mut self, local: &mut Local) {
        if let Some(moved) = self.0.get(local.0) {
            *local = *moved;
        }
    }
}

/// Puts what a local holds in the one place that reads it.
struct Put(Local, Option<Expression>);

impl Change for Put {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        if *found != Expression::Local(self.0) {
            return false;
        }
        let Some(value) = self.1.take() else {
            return false;
        };
        *found = value;

        true
    }
}

/// Reads the value the loop stands at from a local.
struct Stands(Local, Local);

impl Change for Stands {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        let stands = matches!(found, Expression::Current(each, _) if *each == self.0);
        if stands {
            *found = Expression::Local(self.1);
        }

        stands
    }
}

/// A call of a method with `yield` that is passed to a function: the method, and which of its own arguments are such
/// calls.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Passed {
    method: usize,
    arguments: Vec<Option<Passed>>,
}

struct Sources {
    /// Whether each function's body can stand in a loop.
    opens: Vec<bool>,
    seen: BTreeSet<usize>,
    /// The functions being written, which stand in no loop of their own.
    busy: BTreeSet<usize>,
    /// Whether the program has a class that runs code as an object is released, so an object has to be released where
    /// the paused body would be.
    destructs: bool,
    /// The functions written again, by what they are passed at each of their parameters.
    written: BTreeMap<(usize, Vec<Option<Passed>>), FunctionId>,
    functions: Vec<Function>,
}

impl Sources {
    fn visit(&mut self, id: usize) {
        if !self.seen.insert(id) {
            return;
        }
        self.busy.insert(id);
        let mut function = self.functions[id].clone();
        function.body = self.statements(std::mem::take(&mut function.body), &mut function.locals);
        self.deepened(&mut function);
        self.functions[id] = function;
        self.busy.remove(&id);
    }

    /// The method the expression calls whose body can stand in a loop, and its arguments. An `Iterable` made of a `List`
    /// or a `Map` calls the one that gives its elements, and what it keeps for a test of the `Iterable` is read by none.
    fn opened(&self, expression: &Expression) -> Option<(usize, Vec<Expression>)> {
        let (held, called) = match without_site(expression) {
            Expression::Then(set, called) => match set.as_ref() {
                Expression::Assign(held, collection) => (Some((*held, collection)), called.as_ref()),
                _ => return None,
            },
            called => (None, called),
        };
        let called = match without_site(called) {
            Expression::Kept(called, _) => called.as_ref(),
            called => called,
        };
        let Expression::Call(function, values) = without_site(called) else {
            return None;
        };
        if !self.opens[function.0] {
            return None;
        }
        match (held, values.as_slice()) {
            (None, _) => Some((function.0, values.clone())),
            (Some((held, collection)), [Expression::Local(read)]) if *read == held => {
                Some((function.0, vec![collection.as_ref().clone()]))
            }
            _ => None,
        }
    }

    /// What the function gives where it does nothing but hand out the paused body that it asks another one for.
    fn hands_out(&self, called: &Expression) -> Option<(usize, &Expression)> {
        let called = match without_site(called) {
            Expression::Kept(called, _) => without_site(called),
            called => called,
        };
        let Expression::Call(function, values) = called else {
            return None;
        };
        let taker = &self.functions[function.0];
        let [Statement::Return(Some(given))] = taker.body.as_slice() else {
            return None;
        };
        let is_plain = !taker.asynchronous && taker.yields.is_none() && taker.returns == Some(Type::Async);
        let hands = is_plain && matches!(without_site(given), Expression::Call(..) | Expression::Kept(..));

        (hands && !self.destructs && values.iter().all(|value| self.opened(value).is_none()))
            .then_some((function.0, given))
    }

    /// Has the source call the method itself where it calls functions that hand its paused body out, and gives the
    /// locals that hold what they are passed.
    fn handed(&self, source: &mut Expression, locals: &mut Vec<Type>, written: &mut Vec<Statement>) -> Vec<Local> {
        let mut held = Vec::new();
        for _ in 0..DEEPEST {
            let Some((function, given)) = self.hands_out(source) else {
                break;
            };
            let first = locals.len();
            let mut given = given.clone();
            locals.extend(&self.functions[function].locals);
            let numbers: Vec<Local> = (first..locals.len()).map(Local).collect();
            walk::expression(&mut given, &mut Moved(&numbers));
            let mut called = std::mem::replace(source, given);
            while let Expression::At(_, inner) | Expression::Kept(inner, _) = called {
                called = *inner;
            }
            if let Expression::Call(_, values) = called {
                written.extend(numbers.iter().zip(values).map(|(local, value)| Statement::Set(*local, value)));
            }
            held.extend(numbers.into_iter().filter(|local| locals[local.0].is_counted()));
        }

        held
    }

    fn statements(&mut self, list: Vec<Statement>, locals: &mut Vec<Type>) -> Vec<Statement> {
        let mut written = Vec::with_capacity(list.len());
        let mut rest: std::collections::VecDeque<Statement> = list.into();
        while let Some(mut statement) = rest.pop_front() {
            if let Statement::Set(each, source) = &mut statement
                && let Some(place) = reader(rest.make_contiguous(), *each)
            {
                for local in self.handed(source, locals, &mut written) {
                    rest.insert(place + 1, Statement::Set(local, Expression::Null(locals[local.0])));
                }
            }
            if let Statement::Set(each, source) = &statement
                && let Some((method, values)) = self.opened(source)
                && !self.busy.contains(&method)
                && let Some(place) = reader(rest.make_contiguous(), *each)
            {
                self.visit(method);
                if let Some(read) = rest.get(place).and_then(reading)
                    && self.fits(method, &read)
                    && !self.hands(method)
                {
                    let before: Vec<Statement> = rest.drain(..place).collect();
                    rest.pop_front();
                    self.open(method, values, before, read, locals, &mut written);

                    continue;
                }
            }
            match &mut statement {
                Statement::If { then, otherwise, .. } => {
                    *then = self.statements(std::mem::take(then), locals);
                    *otherwise = self.statements(std::mem::take(otherwise), locals);
                }
                Statement::Loop { body, .. } => *body = self.statements(std::mem::take(body), locals),
                Statement::Try { body, catches, finally } => {
                    *body = self.statements(std::mem::take(body), locals);
                    for catch in catches {
                        catch.body = self.statements(std::mem::take(&mut catch.body), locals);
                    }
                    *finally = self.statements(std::mem::take(finally), locals);
                }
                _ => {}
            }
            walk::statements(std::slice::from_mut(&mut statement), &mut Calls(self));
            written.push(statement);
        }

        written
    }

    fn fits(&self, method: usize, read: &Reading) -> bool {
        let body = &self.functions[method].body;

        parts_in(body) <= LARGEST && (yields_in(body) == 1 || parts_in(&read.turn) <= SMALL)
    }

    /// Writes the body of the method, called with `values`, with the turn of `read` in place of each `yield`.
    fn open(
        &mut self,
        method: usize,
        values: Vec<Expression>,
        before: Vec<Statement>,
        read: Reading,
        locals: &mut Vec<Type>,
        written: &mut Vec<Statement>,
    ) {
        let opened = self.functions[method].clone();
        let numbers: Vec<Local> = (0..opened.locals.len()).map(|at| Local(locals.len() + at)).collect();
        locals.extend(&opened.locals);
        let mut body = opened.body.clone();
        walk::statements(&mut body, &mut Moved(&numbers));
        let mut passes = false;
        for (at, value) in values.into_iter().enumerate() {
            if self.opened(&value).is_some() && read_once(&opened, at) {
                let call = self.apart(value, locals, written);
                walk::statements(&mut body, &mut Put(numbers[at], Some(call)));
                passes = true;
            } else {
                let mut set = Statement::Set(numbers[at], value);
                walk::statements(std::slice::from_mut(&mut set), &mut Calls(self));
                written.push(set);
            }
        }
        for statement in before {
            written.extend(self.statements(vec![statement], locals));
        }
        if passes {
            body = self.statements(body, locals);
        }
        let turn = self.statements(read.turn, locals);
        let mut loops = Loops { once: false, wraps: read.guard.is_some() || has_return(&body) };
        find_exits(&turn, 0, &mut loops);
        let opening = Opening { each: read.each, guard: read.guard, turn, loops };
        let mut body = opening.body(body, 0, locals);
        if opening.loops.wraps {
            body.push(Statement::Break(0));
            body =
                vec![Statement::Loop { condition: Expression::Bool(true), body, step: Vec::new(), test_first: true }];
        }
        if let Some(guard) = &opening.guard {
            body = vec![Statement::If { condition: guard.clone(), then: body, otherwise: Vec::new() }];
        }
        // What the paused body held goes with it.
        let ends = numbers.iter().zip(&opened.locals).filter(|(_, kind)| kind.is_counted());
        let ends: Vec<Statement> = ends.map(|(local, kind)| Statement::Set(*local, Expression::Null(*kind))).collect();
        if self.destructs && !ends.is_empty() {
            written.push(Statement::Try { body, catches: Vec::new(), finally: ends });
        } else {
            written.append(&mut body);
            written.extend(ends);
        }
    }

    /// The call with each of its values worked out before it, in a local of its own.
    fn apart(&mut self, call: Expression, locals: &mut Vec<Type>, written: &mut Vec<Statement>) -> Expression {
        let Some((method, values)) = self.opened(&call) else {
            return call;
        };
        let kinds = self.functions[method].locals.clone();
        let mut held = Vec::with_capacity(values.len());
        for (mut value, kind) in values.into_iter().zip(kinds) {
            if self.opened(&value).is_some() {
                held.push(self.apart(value, locals, written));
                continue;
            }
            let local = Local(locals.len());
            locals.push(kind);
            walk::expression(&mut value, &mut Calls(self));
            written.push(Statement::Set(local, value));
            held.push(Expression::Local(local));
        }

        Expression::Call(FunctionId(method), held)
    }

    /// What is passed where the expression calls a method whose body can stand in a loop.
    fn passed(&self, value: &Expression) -> Option<Passed> {
        let (method, values) = self.opened(value)?;

        Some(Passed { method, arguments: values.iter().map(|value| self.passed(value)).collect() })
    }

    /// The values the call works out, in the order it does, where each call `passed` names is made by the function it
    /// is passed to.
    fn flat(&self, value: Expression, passed: Option<&Passed>, values: &mut Vec<Expression>) {
        match (passed, self.opened(&value)) {
            (Some(passed), Some((_, given))) => {
                for (value, passed) in given.into_iter().zip(&passed.arguments) {
                    self.flat(value, passed.as_ref(), values);
                }
            }
            _ => values.push(value),
        }
    }

    /// The call of `passed` over the parameters that follow those in `kinds`, whose types it adds there.
    fn call(&self, passed: &Passed, kinds: &mut Vec<Type>) -> Expression {
        let taken = self.functions[passed.method].locals.clone();
        let mut values = Vec::with_capacity(passed.arguments.len());
        for (argument, kind) in passed.arguments.iter().zip(taken) {
            if let Some(passed) = argument {
                values.push(self.call(passed, kinds));
            } else {
                values.push(Expression::Local(Local(kinds.len())));
                kinds.push(kind);
            }
        }

        Expression::Call(FunctionId(passed.method), values)
    }

    /// The function that makes itself what `passed` names of the calls it is passed.
    fn again(&mut self, function: usize, passed: Vec<Option<Passed>>) -> Option<FunctionId> {
        let key = (function, passed);
        if let Some(written) = self.written.get(&key) {
            return Some(*written);
        }
        if self.written.len() >= MOST {
            return None;
        }
        let mut copy = self.functions[function].clone();
        let mut kinds = Vec::new();
        let mut numbers = Vec::new();
        let mut calls = Vec::new();
        for (at, argument) in key.1.iter().enumerate() {
            if let Some(passed) = argument {
                calls.push((Local(at), self.call(passed, &mut kinds)));
                numbers.push(Local(usize::MAX - at));
            } else {
                numbers.push(Local(kinds.len()));
                kinds.push(copy.locals[at]);
            }
        }
        let parameters = kinds.len();
        for kind in copy.locals.iter().skip(copy.parameters) {
            numbers.push(Local(kinds.len()));
            kinds.push(*kind);
        }
        walk::statements(&mut copy.body, &mut Moved(&numbers));
        for (at, call) in calls {
            walk::statements(&mut copy.body, &mut Put(numbers[at.0], Some(call)));
        }
        copy.parameters = parameters;
        copy.locals = kinds;
        let id = FunctionId(self.functions.len());
        self.opens.push(opens(&copy));
        self.functions.push(copy);
        self.written.insert(key, id);
        self.visit(id.0);

        Some(id)
    }
}

/// Has each call that passes a method's paused body to a function that reads it once run a function that makes it.
struct Calls<'program>(&'program mut Sources);

impl Change for Calls<'_> {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        let Expression::Call(function, values) = found else {
            return false;
        };
        let taker = &self.0.functions[function.0];
        if taker.asynchronous || taker.yields.is_some() || self.0.busy.contains(&function.0) {
            return false;
        }
        let passed: Vec<Option<Passed>> = values
            .iter()
            .enumerate()
            .map(|(at, value)| self.0.passed(value).filter(|_| read_once(taker, at)))
            .collect();
        if passed.iter().all(Option::is_none) {
            return false;
        }
        let Some(again) = self.0.again(function.0, passed.clone()) else {
            return false;
        };
        let mut given = Vec::new();
        for (value, passed) in std::mem::take(values).into_iter().zip(&passed) {
            self.0.flat(value, passed.as_ref(), &mut given);
        }
        *function = again;
        *values = given;

        false
    }
}

fn has_return(statements: &[Statement]) -> bool {
    let mut returns = false;
    each_in(statements, &mut |node| returns |= matches!(node, Node::Statement(Statement::Return(_))));

    returns
}

/// The loops of one turn that the code around it needs: one a `continue` of the turn leaves, and one around the whole
/// body, which a `break` of the turn and a `return` of the body leave.
#[derive(Debug, Clone, Copy)]
struct Loops {
    once: bool,
    wraps: bool,
}

fn find_exits(statements: &[Statement], inside: usize, loops: &mut Loops) {
    for statement in statements {
        match statement {
            Statement::Continue(out) => loops.once |= *out == inside,
            Statement::Break(out) => loops.wraps |= *out == inside,
            Statement::If { then, otherwise, .. } => {
                find_exits(then, inside, loops);
                find_exits(otherwise, inside, loops);
            }
            Statement::Loop { body, step, .. } => {
                find_exits(body, inside + 1, loops);
                find_exits(step, inside + 1, loops);
            }
            Statement::Try { body, catches, finally } => {
                find_exits(body, inside, loops);
                for catch in catches {
                    find_exits(&catch.body, inside, loops);
                }
                find_exits(finally, inside, loops);
            }
            _ => {}
        }
    }
}

/// One loop whose turn goes in place of each `yield` of a body.
struct Opening {
    each: Local,
    guard: Option<Expression>,
    turn: Vec<Statement>,
    loops: Loops,
}

impl Opening {
    /// The statements of the body, which stand in `depth` of its loops.
    fn body(&self, statements: Vec<Statement>, depth: usize, locals: &mut Vec<Type>) -> Vec<Statement> {
        let mut written = Vec::with_capacity(statements.len());
        for statement in statements {
            match statement {
                Statement::Yield(value) => self.gives(value, depth, locals, &mut written),
                Statement::Return(_) => written.push(Statement::Break(depth)),
                Statement::If { condition, then, otherwise } => written.push(Statement::If {
                    condition,
                    then: self.body(then, depth, locals),
                    otherwise: self.body(otherwise, depth, locals),
                }),
                Statement::Loop { condition, body, step, test_first } => written.push(Statement::Loop {
                    condition,
                    body: self.body(body, depth + 1, locals),
                    step,
                    test_first,
                }),
                Statement::Try { body, mut catches, finally } => {
                    let body = self.body(body, depth, locals);
                    for catch in &mut catches {
                        catch.body = self.body(std::mem::take(&mut catch.body), depth, locals);
                    }
                    written.push(Statement::Try { body, catches, finally: self.body(finally, depth, locals) });
                }
                other => written.push(other),
            }
        }

        written
    }

    /// The turn over the value a `yield` gives.
    fn gives(&self, value: Expression, depth: usize, locals: &mut Vec<Type>, written: &mut Vec<Statement>) {
        let mut turn = self.moved(&self.turn, 0, depth);
        let mut stands = 0usize;
        let mut kind = None;
        each_in(&turn, &mut |node| {
            if let Node::Expression(Expression::Current(each, held)) = node
                && *each == self.each
            {
                stands += 1;
                kind = Some(*held);
            }
        });
        match (turn.first_mut(), kind) {
            (Some(Statement::Set(_, first)), Some(_)) if stands == 1 && matches!(first, Expression::Current(..)) => {
                *first = value;
            }
            (_, Some(kind)) => {
                let held = Local(locals.len());
                locals.push(kind);
                walk::statements(&mut turn, &mut Stands(self.each, held));
                turn.insert(0, Statement::Set(held, value));
            }
            (_, None) => turn.insert(0, Statement::Evaluate(value)),
        }
        if self.loops.once {
            turn.push(Statement::Break(0));
            written.push(Statement::Loop {
                condition: Expression::Bool(true),
                body: turn,
                step: Vec::new(),
                test_first: true,
            });
        } else {
            written.append(&mut turn);
        }
        if let Some(guard) = &self.guard {
            written.push(Statement::If {
                condition: Expression::Unary(Unary::Not, Box::new(guard.clone())),
                then: vec![Statement::Break(depth)],
                otherwise: Vec::new(),
            });
        }
    }

    /// The statements of the turn, `inside` loops of its own, where each `break` and `continue` that leaves the turn
    /// counts the loops around it now.
    fn moved(&self, statements: &[Statement], inside: usize, depth: usize) -> Vec<Statement> {
        let once = usize::from(self.loops.once);
        // The loops out to the one the whole body is in, and to the first one past it.
        let whole = inside + once + depth;
        let past = whole + usize::from(self.loops.wraps);
        statements
            .iter()
            .map(|statement| match statement {
                Statement::Break(out) if *out == inside => Statement::Break(whole),
                Statement::Break(out) if *out > inside => Statement::Break(past + out - inside - 1),
                Statement::Continue(out) if *out == inside => Statement::Break(inside),
                Statement::Continue(out) if *out > inside => Statement::Continue(past + out - inside - 1),
                Statement::If { condition, then, otherwise } => Statement::If {
                    condition: condition.clone(),
                    then: self.moved(then, inside, depth),
                    otherwise: self.moved(otherwise, inside, depth),
                },
                Statement::Loop { condition, body, step, test_first } => Statement::Loop {
                    condition: condition.clone(),
                    body: self.moved(body, inside + 1, depth),
                    step: self.moved(step, inside + 1, depth),
                    test_first: *test_first,
                },
                Statement::Try { body, catches, finally } => Statement::Try {
                    body: self.moved(body, inside, depth),
                    catches: catches
                        .iter()
                        .map(|catch| {
                            let mut catch = catch.clone();
                            catch.body = self.moved(&catch.body, inside, depth);

                            catch
                        })
                        .collect(),
                    finally: self.moved(finally, inside, depth),
                },
                other => other.clone(),
            })
            .collect()
    }
}
