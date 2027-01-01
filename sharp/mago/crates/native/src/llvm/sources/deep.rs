//! Has a method with `yield` that calls itself, as one that walks a tree does, run the turn of the loop that reads it.
//!
//! `yield ...this.visited(node.left)` hands each value on through as many paused bodies as the tree is deep. A turn
//! that only changes a few numbers of the function around it can stand in the method instead: the method takes those
//! numbers, runs the turn where it has a `yield`, and gives them back, and a call of itself is a plain call.

use super::Moved;
use super::Opening;
use super::Reading;
use super::Sources;
use super::find_exits;
use super::has_return;
use super::reading;
use super::runs_code;
use crate::llvm::borrow::Node;
use crate::llvm::borrow::each;
use crate::llvm::borrow::each_in;
use crate::llvm::borrow::each_named;
use crate::llvm::borrow::each_written;
use crate::llvm::borrow::without_site;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Numbers;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk;
use crate::walk::Change;

/// What a turn does with the locals of the function around it.
struct Outside {
    reads: Vec<Local>,
    /// The numbers it changes.
    changes: Vec<Local>,
    /// Those that only the turn names.
    own: Vec<Local>,
}

/// How a function gives the numbers a turn changes back.
enum Gives {
    Nothing,
    One(Local),
    Some(Numbers, Vec<Local>),
}

impl Gives {
    fn of(changes: &[Local], locals: &[Type]) -> Option<Self> {
        let kinds: Vec<Type> = changes.iter().map(|local| locals[local.0]).collect();

        match *changes {
            [] => Some(Self::Nothing),
            [one] => (!kinds[0].is_counted()).then_some(Self::One(one)),
            _ => Numbers::of(&kinds).map(|kinds| Self::Some(kinds, changes.to_vec())),
        }
    }

    fn moved(&self, numbers: &[Local]) -> Self {
        match self {
            Self::Nothing => Self::Nothing,
            Self::One(local) => Self::One(numbers[local.0]),
            Self::Some(kinds, locals) => Self::Some(*kinds, locals.iter().map(|local| numbers[local.0]).collect()),
        }
    }

    fn kind(&self, locals: &[Type]) -> Option<Type> {
        match self {
            Self::Nothing => None,
            Self::One(local) => Some(locals[local.0]),
            Self::Some(kinds, _) => Some(Type::Numbers(*kinds)),
        }
    }

    fn value(&self) -> Option<Expression> {
        match self {
            Self::Nothing => None,
            Self::One(local) => Some(Expression::Local(*local)),
            Self::Some(kinds, locals) => {
                Some(Expression::Numbers(*kinds, locals.iter().copied().map(Expression::Local).collect()))
            }
        }
    }

    /// Sets the numbers to those the call gives.
    fn take(&self, call: Expression, locals: &mut Vec<Type>, written: &mut Vec<Statement>) {
        match self {
            Self::Nothing => written.push(Statement::Evaluate(call)),
            Self::One(local) => written.push(Statement::Set(*local, call)),
            Self::Some(kinds, changed) => {
                let given = Local(locals.len());
                locals.push(Type::Numbers(*kinds));
                written.push(Statement::Set(given, call));
                for (at, local) in changed.iter().enumerate() {
                    let number = Expression::Number(Box::new(Expression::Local(given)), at);
                    written.push(Statement::Set(*local, number));
                }
            }
        }
    }
}

/// Whether the turn does nothing but give each value on.
fn hands_on(read: &Reading) -> bool {
    let is_value = |value: &Expression| matches!(value, Expression::Current(each, _) if *each == read.each);

    read.guard.is_none()
        && match read.turn.as_slice() {
            [Statement::Yield(value)] => is_value(without_site(value)),
            [Statement::Set(held, value), Statement::Yield(given)] => {
                is_value(without_site(value)) && *without_site(given) == Expression::Local(*held)
            }
            _ => false,
        }
}

/// Whether the turn goes on after it in any way but to the next value.
fn leaves(statements: &[Statement], inside: usize) -> bool {
    statements.iter().any(|statement| match statement {
        Statement::Break(out) => *out >= inside,
        Statement::Continue(out) => *out > inside,
        Statement::If { then, otherwise, .. } => leaves(then, inside) || leaves(otherwise, inside),
        Statement::Loop { body, step, .. } => leaves(body, inside + 1) || leaves(step, inside + 1),
        Statement::Try { body, catches, finally } => {
            leaves(body, inside) || catches.iter().any(|catch| leaves(&catch.body, inside)) || leaves(finally, inside)
        }
        _ => false,
    })
}

fn is_guarded(statements: &[Statement]) -> bool {
    let mut guarded = false;
    each_in(statements, &mut |node| {
        guarded |= matches!(node, Node::Statement(Statement::Try { catches, finally, .. })
            if !catches.is_empty() || runs_code(finally));
    });

    guarded
}

/// How often the statements name each local.
struct Named(Vec<usize>);

impl Change for Named {
    fn local(&mut self, local: &mut Local) {
        self.0[local.0] += 1;
    }
}

fn names_in(statements: &[Statement], locals: &[Type]) -> Vec<usize> {
    let mut named = Named(vec![0; locals.len()]);
    walk::statements(&mut statements.to_vec(), &mut named);

    named.0
}

/// The function around a loop, as it was before any of its loops changed.
struct Around {
    /// How often it names each of its locals.
    named: Vec<usize>,
    /// Whether it goes on after something in it throws.
    guarded: bool,
}

impl Around {
    fn outside(&self, read: &Reading, locals: &[Type]) -> Option<Outside> {
        let named = names_in(&read.turn, locals);
        let mut first: Vec<Option<bool>> = vec![None; locals.len()];
        let mut written = vec![false; locals.len()];
        let mut is_plain = true;
        each_in(&read.turn, &mut |node| {
            each_written(node, &mut |local| written[local.0] = true);
            let set = match node {
                Node::Statement(Statement::Set(local, value)) => Some((local, value)),
                Node::Expression(Expression::Assign(local, value)) => Some((local, value.as_ref())),
                _ => None,
            };
            if let Some((local, value)) = set {
                let mut reads = false;
                each(value, &mut |node| each_named(node, &mut |named| reads |= named == *local));
                first[local.0].get_or_insert(!reads);
            }
            each_named(node, &mut |local| {
                first[local.0].get_or_insert(false);
            });
            is_plain &= !matches!(
                node,
                Node::Statement(Statement::Return(_) | Statement::Yield(_))
                    | Node::Expression(
                        Expression::Address(_)
                            | Expression::Await(..)
                            | Expression::Wait(_)
                            | Expression::Pause
                            | Expression::Begin(_)
                            | Expression::Poll(_)
                            | Expression::Cancel(_)
                    )
            );
        });
        if !is_plain || leaves(&read.turn, 0) {
            return None;
        }
        let mut outside = Outside { reads: Vec::new(), changes: Vec::new(), own: Vec::new() };
        for (at, count) in named.iter().enumerate().filter(|(at, count)| **count > 0 && Local(*at) != read.each) {
            // One that the loops inside the turn were given since is the turn's own.
            let is_own = self.named.get(at).is_none_or(|all| all == count && first[at] == Some(true));
            let list = if is_own {
                &mut outside.own
            } else if written[at] {
                &mut outside.changes
            } else {
                &mut outside.reads
            };
            list.push(Local(at));
        }

        (outside.changes.is_empty() || !self.guarded).then_some(outside)
    }
}

impl Sources {
    /// Whether the method hands on each value of each call it makes of itself, and makes one.
    pub(super) fn hands(&self, method: usize) -> bool {
        let body = &self.functions[method].body;
        let (mut calls, mut handed) = (0, 0);
        each_in(body, &mut |node| {
            calls += usize::from(matches!(node, Node::Expression(Expression::Call(called, _)) if called.0 == method));
        });
        if calls > 0 {
            self.count_handed(body, method, &mut handed);
        }

        calls > 0 && calls == handed
    }

    fn count_handed(&self, statements: &[Statement], method: usize, handed: &mut usize) {
        for (at, statement) in statements.iter().enumerate() {
            match statement {
                Statement::Set(each, source) => {
                    *handed += usize::from(
                        self.opened(source).is_some_and(|(called, _)| called == method)
                            && statements
                                .get(at + 1)
                                .and_then(reading)
                                .is_some_and(|read| read.each == *each && hands_on(&read)),
                    );
                }
                Statement::If { then, otherwise, .. } => {
                    self.count_handed(then, method, handed);
                    self.count_handed(otherwise, method, handed);
                }
                Statement::Loop { body, .. } | Statement::Try { body, .. } => {
                    self.count_handed(body, method, handed);
                }
                _ => {}
            }
        }
    }

    /// Writes each loop over such a method in the function as a call of one that runs its turn.
    pub(super) fn deepened(&mut self, function: &mut Function) {
        if !self.reads_deep(&function.body) {
            return;
        }
        let around = Around { named: names_in(&function.body, &function.locals), guarded: is_guarded(&function.body) };
        function.body = self.deep(std::mem::take(&mut function.body), &mut function.locals, &around);
    }

    fn reads_deep(&self, statements: &[Statement]) -> bool {
        let mut reads = false;
        each_in(statements, &mut |node| {
            reads |= matches!(node, Node::Expression(Expression::Call(called, _))
                if self.opens[called.0] && !self.busy.contains(&called.0) && self.hands(called.0));
        });

        reads
    }

    fn deep(&mut self, list: Vec<Statement>, locals: &mut Vec<Type>, around: &Around) -> Vec<Statement> {
        let mut written = Vec::with_capacity(list.len());
        let mut rest = list.into_iter().peekable();
        while let Some(mut statement) = rest.next() {
            match &mut statement {
                Statement::Set(each, source) => {
                    if let Some((method, values)) = self.opened(source)
                        && !self.busy.contains(&method)
                        && self.hands(method)
                        && let Some(mut read) = rest.peek().and_then(reading)
                        && read.each == *each
                    {
                        read.turn = self.deep(read.turn, locals, around);
                        if self.stand(method, values, read, locals, around, &mut written) {
                            rest.next();

                            continue;
                        }
                    }
                }
                Statement::If { then, otherwise, .. } => {
                    *then = self.deep(std::mem::take(then), locals, around);
                    *otherwise = self.deep(std::mem::take(otherwise), locals, around);
                }
                Statement::Loop { body, .. } => *body = self.deep(std::mem::take(body), locals, around),
                Statement::Try { body, catches, finally } => {
                    *body = self.deep(std::mem::take(body), locals, around);
                    for catch in catches {
                        catch.body = self.deep(std::mem::take(&mut catch.body), locals, around);
                    }
                    *finally = self.deep(std::mem::take(finally), locals, around);
                }
                _ => {}
            }
            written.push(statement);
        }

        written
    }

    /// Writes the loop over the method, called with `values`: as a call of a function that runs the turn where it can
    /// be one, and else with the body of the method in its place, where that is small.
    fn stand(
        &mut self,
        method: usize,
        mut values: Vec<Expression>,
        read: Reading,
        locals: &mut Vec<Type>,
        around: &Around,
        written: &mut Vec<Statement>,
    ) -> bool {
        if !self.fits(method, &read) {
            return false;
        }
        let outside = if read.guard.is_none() && !self.destructs { around.outside(&read, locals) } else { None };
        let gives = outside.as_ref().and_then(|outside| Gives::of(&outside.changes, locals));
        if let (Some(outside), Some(gives)) = (outside, gives) {
            let function = self.walker(method, &read, &outside, &gives, locals);
            let taken = outside.reads.iter().chain(&outside.changes);
            values.extend(taken.copied().map(Expression::Local));
            gives.take(Expression::Call(function, values), locals, written);

            return true;
        }
        self.open(method, values, Vec::new(), read, locals, written);

        true
    }

    /// The function that does what the method does, with the turn in place of each `yield`.
    fn walker(
        &mut self,
        method: usize,
        read: &Reading,
        outside: &Outside,
        gives: &Gives,
        locals: &[Type],
    ) -> FunctionId {
        let id = FunctionId(self.functions.len());
        let walks = self.functions[method].clone();
        let (taken, rest) = walks.locals.split_at(walks.parameters);
        let mut kinds = taken.to_vec();
        let mut turned = vec![Local(usize::MAX); locals.len()];
        for local in outside.reads.iter().chain(&outside.changes) {
            turned[local.0] = Local(kinds.len());
            kinds.push(locals[local.0]);
        }
        let parameters = kinds.len();
        let more: Vec<Expression> = (walks.parameters..parameters).map(|at| Expression::Local(Local(at))).collect();
        let numbers: Vec<Local> =
            (0..walks.parameters).chain((0..rest.len()).map(|at| parameters + at)).map(Local).collect();
        kinds.extend(rest);
        for local in outside.own.iter().chain([&read.each]) {
            turned[local.0] = Local(kinds.len());
            kinds.push(locals[local.0]);
        }
        let mut turn = read.turn.clone();
        walk::statements(&mut turn, &mut Moved(&turned));
        let gives = gives.moved(&turned);

        let mut body = walks.body;
        walk::statements(&mut body, &mut Moved(&numbers));
        let body = self.calls_itself(body, (method, id), &more, &gives, &mut kinds);
        let mut loops = super::Loops { once: false, wraps: has_return(&body) };
        find_exits(&turn, 0, &mut loops);
        let opening = Opening { each: turned[read.each.0], guard: None, turn, loops };
        let mut body = opening.body(body, 0, &mut kinds);
        if loops.wraps {
            body.push(Statement::Break(0));
            body =
                vec![Statement::Loop { condition: Expression::Bool(true), body, step: Vec::new(), test_first: true }];
        }
        body.push(Statement::Return(gives.value()));
        let returns = gives.kind(&kinds);
        self.opens.push(false);
        self.seen.insert(id.0);
        self.functions.push(Function { parameters, locals: kinds, returns, yields: None, body, ..walks });

        id
    }

    /// Has the body call the function `into` where it hands on the values of a call of its own method.
    fn calls_itself(
        &self,
        statements: Vec<Statement>,
        (method, into): (usize, FunctionId),
        more: &[Expression],
        gives: &Gives,
        locals: &mut Vec<Type>,
    ) -> Vec<Statement> {
        let mut written = Vec::with_capacity(statements.len());
        let mut rest = statements.into_iter();
        while let Some(mut statement) = rest.next() {
            match &mut statement {
                Statement::Set(_, source) => {
                    if let Some((called, mut values)) = self.opened(source)
                        && called == method
                    {
                        rest.next();
                        values.extend_from_slice(more);
                        gives.take(Expression::Call(into, values), locals, &mut written);

                        continue;
                    }
                }
                Statement::If { then, otherwise, .. } => {
                    for part in [then, otherwise] {
                        *part = self.calls_itself(std::mem::take(part), (method, into), more, gives, locals);
                    }
                }
                Statement::Loop { body, .. } | Statement::Try { body, .. } => {
                    *body = self.calls_itself(std::mem::take(body), (method, into), more, gives, locals);
                }
                _ => {}
            }
            written.push(statement);
        }

        written
    }
}
