//! Where a function lets go of what its locals hold: after the last statement that reads each, as Rust's moves and
//! Swift's lifetimes do, and not only as the function ends. So a loop that reads one large value after another holds one
//! of them at a time.
//!
//! The last read of a local takes its holder over, as a move does, so nothing is counted. A function that keeps an
//! argument, as a constructor does that writes it to a field, takes the holder of that one from its caller.
//!
//! It is the liveness of compilers, worked out backwards over the statements. A local that lends its value to others is
//! read for as long as they are. A value whose end does something, such as an open file, stays until its function ends,
//! where the source shows that it does.

use mago_hash::HashMap;
use mago_hash::HashSet;

use super::borrow::Lender;
use super::borrow::changed_by;
use super::matters::Matters;
use super::matters::leads;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk::Node;
use crate::walk::each;
use crate::walk::each_in;

/// Where a function's locals end.
#[derive(Default)]
pub(super) struct Ends {
    /// The locals each statement is the last to read.
    pub(super) after: HashMap<*const Statement, Vec<Local>>,
    /// The reads of a local that take its holder.
    pub(super) moves: HashSet<*const Expression>,
    /// The locals the function lets go of itself.
    owned: Vec<bool>,
    /// The locals that hold what they hold until the process ends, which frees all of it at once.
    pub(super) last: HashSet<Local>,
}

impl Ends {
    /// Has the function let go of nothing once all that is left of the program is a few more statements. What a local
    /// holds before that still ends after its last read, so what comes next can have its memory.
    pub(super) fn end_the_program(&mut self, program: &Program, function: &Function) {
        let owned = self.owned.iter().enumerate().filter(|(_, owned)| **owned);
        self.last = owned.map(|(local, _)| Local(local)).collect();
        let works = |statement: &&Statement| !is_brief(program, std::slice::from_ref(*statement), BRIEF);
        let brief = function.body.iter().rev().take_while(|statement| !works(statement)).count();
        for statement in &function.body[function.body.len().saturating_sub(brief + 1)..] {
            self.after.remove(&std::ptr::from_ref(statement));
        }
    }
}

/// How deep the calls of a function are followed to see that it does little.
const BRIEF: usize = 4;

/// Whether the statements run no loop, themselves or in what they call.
fn is_brief(program: &Program, statements: &[Statement], depth: usize) -> bool {
    let mut brief = true;
    each_in(statements, &mut |node| {
        brief &= match node {
            Node::Statement(Statement::Loop { .. } | Statement::ForEach { .. } | Statement::Goto(_)) => false,
            Node::Expression(
                Expression::Call(function, _) | Expression::New(_, function, _) | Expression::Value(_, function, _),
            ) => {
                let called = &program.functions[function.0];

                depth > 0 && !called.asynchronous && is_brief(program, &called.body, depth - 1)
            }
            Node::Expression(
                Expression::Invoke(..)
                | Expression::Sorted(..)
                | Expression::Ranked(..)
                | Expression::Parallel(..)
                | Expression::Await(..),
            ) => false,
            _ => true,
        };
    });

    brief
}

/// The function that the program ends after, where its start calls one alone and nothing else calls that.
pub(super) fn last(program: &Program) -> Option<FunctionId> {
    let start = &program.functions[program.main.0];
    if program.worker.is_some() || start.asynchronous {
        return None;
    }
    let calls = |body: &[Statement], called: &mut Vec<FunctionId>| {
        each_in(body, &mut |node| {
            if let Node::Expression(Expression::Call(function, _)) = node {
                called.push(*function);
            }
        });
    };
    let (mut first, mut all) = (Vec::new(), Vec::new());
    calls(&start.body, &mut first);
    program.functions.iter().for_each(|function| calls(&function.body, &mut all));
    let [function] = first[..] else {
        return None;
    };
    let called = &program.functions[function.0];

    (all.iter().filter(|called| **called == function).count() == 1 && !called.asynchronous && called.yields.is_none())
        .then_some(function)
}

/// Which arguments each function takes the holder of, by its parameters.
pub(super) type Taken = Vec<Vec<bool>>;

/// The parameters whose holder each function takes over: those it keeps in a field, a list or its result, where only
/// calls the compiler writes run it.
pub(super) fn taken(program: &Program) -> Taken {
    let mut known = vec![true; program.functions.len()];
    let worker = program.worker.as_ref().map(|worker| [worker.start.0, worker.stop.0]);
    let methods = if super::finds_by_name(program) { crate::flat::methods_of } else { crate::flat::called_through };
    let outside = program.classes.iter().flat_map(methods);
    for function in outside.chain(worker.into_iter().flatten()).chain([program.main.0]) {
        known[function] = false;
    }
    for function in &program.functions {
        each_in(&function.body, &mut |node| {
            if let Node::Expression(
                Expression::Sorted(called, ..) | Expression::Ranked(called, ..) | Expression::Parallel(called, ..),
            ) = node
            {
                known[called.0] = false;
            }
        });
    }
    let of = |(function, known): (&Function, bool)| {
        let mut taken = vec![false; function.parameters];
        if !known || function.asynchronous || function.yields.is_some() {
            return taken;
        }
        let mut keep = |value: &Expression| {
            let mut value = value;
            while let Expression::At(_, inner) = value {
                value = inner;
            }
            if let Expression::Local(local) = value
                && let Some(taken) = taken.get_mut(local.0)
            {
                *taken = function.locals[local.0].is_counted();
            }
        };
        let (mut changed, mut copied, mut written) = (Vec::new(), Vec::new(), Vec::new());
        each_in(&function.body, &mut |node| {
            match node {
                Node::Expression(
                    Expression::SetField(.., value)
                    | Expression::Sorted(_, _, value, _)
                    | Expression::Ranked(_, _, value, _),
                ) => keep(value),
                Node::Expression(Expression::Initialize(_, _, values)) => {
                    for (_, value) in values {
                        keep(value);
                    }
                }
                Node::Expression(Expression::List(_, values) | Expression::Given(_, _, values)) => {
                    values.iter().for_each(&mut keep);
                }
                Node::Expression(Expression::Put(_, _, Some(value), _) | Expression::ListJoin(_, value, _)) => {
                    keep(value)
                }
                Node::Statement(Statement::Set(local, value)) => copied.push((*local, value)),
                Node::Statement(Statement::Append(_, value) | Statement::Return(Some(value))) => keep(value),
                _ => {}
            }
            if !matches!(node, Node::Statement(Statement::Set(..))) {
                changed_by(node, &mut |local| written.push(local));
            }
            changed_by(node, &mut |local| changed.push(local.0));
        });
        // `let own = given; own.add(item);` changes the caller's own value where the caller is done with it.
        for (local, value) in copied {
            if written.contains(&local) {
                keep(value);
            }
        }
        // The caller's holder keeps what a parameter that is written again held first.
        for local in changed {
            if let Some(taken) = taken.get_mut(local) {
                *taken = false;
            }
        }

        taken
    };

    program.functions.iter().zip(known).map(of).collect()
}

/// Which of the function's locals each statement is the last to read, of those it holds itself.
pub(super) fn ends(id: usize, function: &Function, lender: &Lender<'_>, matters: &Matters) -> Ends {
    let is_plain = |local: usize, kind: Type| match kind {
        Type::List(Element::Flat(_)) => true,
        kind => kind.is_counted() && (!leads(kind) || !matters.local(id, Local(local))),
    };
    let owned: Vec<bool> = function
        .locals
        .iter()
        .enumerate()
        // The `Async` of a call holds what the call gave it, until it is let go itself.
        .map(|(local, kind)| {
            let is_given = function.asynchronous && local < function.parameters;

            !is_given && is_plain(local, *kind) && !lender.local(Local(local))
        })
        .collect();
    let mut known = function.yields.is_none() && owned.contains(&true);
    let mut from = vec![Vec::new(); owned.len()];
    let mut borrows = |local: &Local, value: &Expression| {
        if lender.local(*local) || lender.is_steady(*local) {
            each(value, &mut |node| {
                if let Node::Expression(Expression::Local(lent)) = node {
                    from[local.0].push(lent.0);
                }
            });
        }
    };
    each_in(&function.body, &mut |node| match node {
        Node::Statement(
            Statement::Frame(..)
            | Statement::Global(_)
            | Statement::Label(_)
            | Statement::Goto(_)
            | Statement::ForEach { .. },
        )
        | Node::Expression(Expression::Address(_)) => known = false,
        Node::Statement(Statement::Set(local, value)) => borrows(local, value),
        Node::Expression(Expression::Assign(local, value)) => borrows(local, value),
        _ => {}
    });
    if !known {
        return Ends::default();
    }
    let mut lives = Lives { owned, from, loops: Vec::new(), held: Set::default(), found: Ends::default(), later: None };
    lives.block(&function.body, Set::default());

    Ends { owned: lives.owned, ..lives.found }
}

/// The locals that are read after each statement of the function.
pub(super) fn reads_after(function: &Function) -> HashMap<*const Statement, Vec<Local>> {
    let count = function.locals.len();
    let mut lives = Lives {
        owned: vec![false; count],
        from: vec![Vec::new(); count],
        loops: Vec::new(),
        held: Set::default(),
        found: Ends::default(),
        later: Some(HashMap::default()),
    };
    lives.block(&function.body, Set::default());

    lives.later.unwrap_or_default()
}

/// The locals that are read later.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Set(Vec<u64>);

impl Set {
    fn has(&self, local: usize) -> bool {
        self.0.get(local / 64).is_some_and(|word| word & (1 << (local % 64)) != 0)
    }

    /// Adds the local, and says whether it is new.
    fn add(&mut self, local: usize) -> bool {
        if self.has(local) {
            return false;
        }
        if self.0.len() <= local / 64 {
            self.0.resize(local / 64 + 1, 0);
        }
        self.0[local / 64] |= 1 << (local % 64);

        true
    }

    fn all(&self) -> impl Iterator<Item = usize> {
        self.0.iter().enumerate().flat_map(|(place, &word)| {
            (0..64).filter(move |bit| word & (1 << bit) != 0).map(move |bit| place * 64 + bit)
        })
    }

    fn remove(&mut self, local: usize) {
        if let Some(word) = self.0.get_mut(local / 64) {
            *word &= !(1 << (local % 64));
        }
    }

    fn join(&mut self, other: &Set) {
        if self.0.len() < other.0.len() {
            self.0.resize(other.0.len(), 0);
        }
        for (word, more) in self.0.iter_mut().zip(&other.0) {
            *word |= more;
        }
    }
}

/// The local the statement writes as the last thing it does, and what it is given.
pub(super) fn set_by(statement: &Statement) -> Option<(Local, &Expression)> {
    match statement {
        Statement::Set(local, value) => Some((*local, value)),
        Statement::Evaluate(expression) => {
            let mut expression = expression;
            while let Expression::At(_, inner) = expression {
                expression = inner;
            }
            let Expression::Assign(local, value) = expression else {
                return None;
            };

            Some((*local, value))
        }
        _ => None,
    }
}

struct Lives {
    /// Whether the function lets go of the local.
    owned: Vec<bool>,
    /// The locals whose values each one may only borrow.
    from: Vec<Vec<usize>>,
    /// What is read after each loop around the statement, and at its next turn, the innermost last.
    loops: Vec<(Set, Set)>,
    /// What a `catch` or a `finally` around the statement reads.
    held: Set,
    found: Ends,
    /// What is read after each statement, where that is what is asked for.
    later: Option<HashMap<*const Statement, Vec<Local>>>,
}

impl Lives {
    /// Adds the local and each it borrows from, which a write may have taken out while the local stayed.
    fn reads(&self, local: usize, live: &mut Set) {
        let mut pending = vec![local];
        let mut added = Set::default();
        while let Some(local) = pending.pop() {
            live.add(local);
            if added.add(local) {
                pending.extend(&self.from[local]);
            }
        }
    }

    fn node(&self, node: Node<'_>, live: &mut Set) {
        match node {
            Node::Expression(Expression::Local(local) | Expression::Valid(local) | Expression::Current(local, _)) => {
                self.reads(local.0, live);
            }
            // A local that is let go of holds nothing, which a write takes the place of.
            Node::Expression(Expression::Assign(..)) | Node::Statement(Statement::Set(..)) => {}
            node => changed_by(node, &mut |local| self.reads(local.0, live)),
        }
    }

    /// Adds what working the expression out reads, and what is read where it leaves a loop.
    fn expression(&self, expression: &Expression, live: &mut Set) {
        match expression {
            Expression::At(_, value) => return self.expression(value, live),
            Expression::Then(first, second) => {
                self.expression(second, live);

                return self.expression(first, live);
            }
            Expression::Conditional(condition, then, otherwise) => {
                let mut other = live.clone();
                self.expression(otherwise, &mut other);
                self.expression(then, live);
                live.join(&other);

                return self.expression(condition, live);
            }
            Expression::And(first, second) | Expression::Or(first, second) => {
                let mut both = live.clone();
                self.expression(second, &mut both);
                live.join(&both);

                return self.expression(first, live);
            }
            Expression::IsNull(value) | Expression::Unary(_, value) => return self.expression(value, live),
            Expression::Assign(local, value) => {
                if !self.held.has(local.0) {
                    live.remove(local.0);
                }

                return self.expression(value, live);
            }
            _ => {}
        }
        each(expression, &mut |node| {
            self.node(node, live);
            if matches!(node, Node::Expression(Expression::Leave(..))) {
                self.leaving(live);
            }
        });
    }

    fn leaving(&self, live: &mut Set) {
        for (after, next) in &self.loops {
            live.join(after);
            live.join(next);
        }
    }

    /// What is read from the start of the statements on, where `live` is read after them.
    fn block(&mut self, statements: &[Statement], mut live: Set) -> Set {
        for statement in statements.iter().rev() {
            live = self.statement(statement, live);
        }

        live
    }

    fn statement(&mut self, statement: &Statement, mut live: Set) -> Set {
        let mut leaves = false;
        let mut read = Set::default();
        let mut named = Set::default();
        let mut inner = 0;
        let mut reads: Vec<(usize, &Expression)> = Vec::new();
        let mut times: Vec<usize> = Vec::new();
        // The last of the reads of a local that a function of the runtime is given twice, as the values and their keys.
        let mut twice: Option<(usize, *const Expression)> = None;
        let set = set_by(statement);
        each_in(std::slice::from_ref(statement), &mut |node| {
            self.node(node, &mut read);
            if let Node::Expression(Expression::Assign(local, _)) | Node::Statement(Statement::Set(local, _)) = node {
                named.add(local.0);
            }
            leaves |= matches!(node, Node::Expression(Expression::Leave(..)));
            inner += usize::from(matches!(node, Node::Statement(_)));
            if let Node::Expression(value @ Expression::Local(local)) = node {
                reads.push((local.0, value));
            }
            if let Node::Expression(Expression::Given(_, _, values)) = node
                && let [Expression::Local(one), value @ Expression::Local(other), ..] = values.as_slice()
                && one == other
            {
                twice = Some((one.0, std::ptr::from_ref(value)));
            }
            let mut each = Set::default();
            self.node(node, &mut each);
            times.extend(each.all());
        });
        named.join(&read);
        live.join(&self.held);
        if leaves {
            self.leaving(&mut live);
        }
        let last = matches!(statement, Statement::Return(_) | Statement::Throw(_));
        let after = if last { self.held.clone() } else { live.clone() };
        if let Some(later) = &mut self.later {
            later.insert(std::ptr::from_ref(statement), after.all().map(Local).collect());
        }
        let ended = named.all().filter(|&local| self.owned[local] && !after.has(local));
        // A loop is walked again with more that is read later, so the last walk says what holds.
        self.found.after.insert(std::ptr::from_ref(statement), ended.map(Local).collect());
        for (local, value) in reads {
            let written = set.is_some_and(|(set, _)| set.0 == local);
            // What the statement writes it reads no more, but where it throws and a `catch` reads it.
            let ends = if written { !self.held.has(local) } else { !after.has(local) };
            let alone = match times.iter().filter(|&&named| named == local).count() {
                1 => true,
                2 => twice == Some((local, std::ptr::from_ref(value))),
                _ => false,
            };
            if inner == 1 && self.owned[local] && ends && alone {
                self.found.moves.insert(std::ptr::from_ref(value));
            } else {
                self.found.moves.remove(&std::ptr::from_ref(value));
            }
        }
        if let Some((local, value)) = set {
            if !self.held.has(local.0) {
                live.remove(local.0);
            }
            self.expression(value, &mut live);

            return live;
        }

        match statement {
            Statement::If { condition, then, otherwise } => {
                let otherwise = self.block(otherwise, live.clone());
                live = self.block(then, live);
                live.join(&otherwise);
                self.expression(condition, &mut live);
            }
            Statement::Loop { condition, body, step, test_first } => {
                let mut test = live.clone();
                self.expression(condition, &mut test);
                loop {
                    let next = self.block(step, test.clone());
                    self.loops.push((live.clone(), next.clone()));
                    let turn = self.block(body, next.clone());
                    self.loops.pop();
                    let mut more = live.clone();
                    more.join(&turn);
                    // The condition can go on with the next turn.
                    more.join(&next);
                    self.expression(condition, &mut more);
                    more.join(&test);
                    if more == test {
                        live = if *test_first { test } else { turn };
                        break;
                    }
                    test = more;
                }
            }
            Statement::Break(out) | Statement::Continue(out) => {
                live = self.held.clone();
                let at = self.loops.len().checked_sub(out + 1).and_then(|at| self.loops.get(at));
                if let Some((after, next)) = at {
                    live.join(if matches!(statement, Statement::Break(_)) { after } else { next });
                }
            }
            Statement::Return(value) => {
                live = self.held.clone();
                if let Some(value) = value {
                    self.expression(value, &mut live);
                }
            }
            Statement::Throw(value) => {
                live = self.held.clone();
                self.expression(value, &mut live);
            }
            Statement::Try { body, catches, finally } => {
                // The `finally` runs before each way out of the `try`.
                let mut past = live.clone();
                self.leaving(&mut past);
                let last = self.block(finally, past);
                let outer = self.held.clone();
                self.held.join(&last);
                let mut caught = last.clone();
                for catch in catches {
                    caught.join(&self.block(&catch.body, last.clone()));
                }
                self.held.join(&caught);
                live = self.block(body, last);
                live.join(&caught);
                self.held = outer;
            }
            _ => live.join(&read),
        }

        live
    }
}
