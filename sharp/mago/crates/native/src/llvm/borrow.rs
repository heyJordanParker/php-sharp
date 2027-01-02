//! What a function only reads, and so counts nowhere, as Swift counts no argument.
//!
//! A caller holds what it passes until the call returns, so no function counts a parameter or `this` it assigns nothing
//! to. What is read from such a value stays held too while nothing changes it: a field that neither the function nor
//! anything it calls writes, and an element of a `List` held that way. The same holds for a local that is written once,
//! ahead of every read of it, as a `const` is: it keeps its value for as long as code that reads it runs. A local that
//! only ever holds what another holder keeps counts nothing either, and so does one that takes what a local leads to
//! while no code that reads the one writes the other, as a loop over a list does. Every other value is counted, as is a lent one once
//! it is kept.
//!
//! An operand is also lent for as long as its operator reads it, from any local that the operands after it do not write.

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use super::flows;
use super::flows::Frees;
use super::letters;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Item;
use crate::mir::Local;
use crate::mir::Part;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;

/// The class and the index of each field that is written while a function runs, after its object is made.
pub(super) type Written = BTreeSet<(usize, usize)>;

/// What one function lends.
#[derive(Clone)]
pub(super) struct Lender<'program> {
    /// Whether each local only ever holds what another holder keeps.
    locals: Vec<bool>,
    /// Whether each local keeps the value it is given for as long as code that reads it runs.
    fixed: Vec<bool>,
    /// Which of them walk what the parameters lead to beside writes of it, as [`flows`](super::flows) finds, or rest on
    /// what another local leads to.
    flows: Vec<bool>,
    written: &'program Written,
    /// Which functions of the program [`quiet`] finds.
    quiet: &'program [bool],
    constructs: bool,
    jumps: bool,
    catches: bool,
}

impl<'program> Lender<'program> {
    /// `frees` says what may let an object go, and is none for a copy that other threads run beside each other.
    pub(super) fn new(
        program: &Program,
        id: usize,
        constructs: bool,
        frees: Option<&Frees>,
        (written, quiet): (&'program Written, &'program [bool]),
    ) -> Self {
        let function = &program.functions[id];
        let count = function.locals.len();
        let mut lender = Self {
            locals: vec![false; count],
            fixed: vec![false; count],
            flows: vec![false; count],
            written,
            quiet,
            constructs,
            jumps: false,
            catches: false,
        };
        each_in(&function.body, &mut |node| {
            lender.catches |= matches!(node, Node::Statement(Statement::Try { .. }));
        });
        // The collector reads the locals of a paused `yield`, and takes each for a holder.
        if function.yields.is_some() {
            return lender;
        }
        let uses = Uses::of(function);
        lender.jumps = uses.jumps;
        lender.fixed = (0..count).map(|local| uses.is_fixed(local, function.parameters)).collect();
        // An `async` body outlives the call that gave its values, so it holds each of them.
        let walks = if function.asynchronous { vec![false; count] } else { lender.walks(function, &uses) };
        if let Some(frees) = frees
            && !uses.jumps
        {
            lender.flows = flows::walks(program, frees, function, &lender);
        }
        if !function.asynchronous && !uses.jumps {
            let mut rests = Vec::new();
            lender.rests(&function.body, &mut rests);
            for local in rests {
                lender.flows[local.0] |= local.0 >= function.parameters;
            }
        }
        let lends = |local: usize| {
            if local < function.parameters {
                !function.asynchronous
            } else {
                lender.fixed[local] || walks[local] || lender.flows[local]
            }
        };
        lender.locals = (0..count).map(lends).collect();
        // A local that some statement gives a value it holds itself is not lent, nor is one that takes it from there.
        loop {
            let mut owned = Vec::new();
            each_in(&function.body, &mut |node| lender.owns(node, function.parameters, &mut owned));
            let mut changed = false;
            for local in owned {
                changed |= std::mem::replace(&mut lender.locals[local.0], false);
            }
            if !changed {
                return lender;
            }
        }
    }

    /// Adds each local that is written once with what another local leads to, where no code writes that one up to the
    /// last statement that names the first. Its list or object then has its holder all that time.
    fn rests(&self, statements: &[Statement], found: &mut Vec<Local>) {
        for (at, statement) in statements.iter().enumerate() {
            match statement {
                Statement::Set(local, value)
                    if self.fixed[local.0] && self.rests_on(value, &statements[at + 1..], *local) =>
                {
                    found.push(*local);
                }
                Statement::If { then, otherwise, .. } => {
                    self.rests(then, found);
                    self.rests(otherwise, found);
                }
                Statement::Loop { body, step, .. } => {
                    self.rests(body, found);
                    self.rests(step, found);
                }
                Statement::ForEach { body, .. } => self.rests(body, found),
                Statement::Try { body, catches, finally } => {
                    self.rests(body, found);
                    for catch in catches {
                        self.rests(&catch.body, found);
                    }
                    self.rests(finally, found);
                }
                _ => {}
            }
        }
    }

    /// Whether the value stays held while the statements `after` name the local that takes it.
    fn rests_on(&self, value: &Expression, after: &[Statement], local: Local) -> bool {
        let mut root = value;
        while let Expression::Field(holder, ..) | Expression::Index(holder, ..) | Expression::At(_, holder) = root {
            root = &**holder;
        }
        let Expression::Local(root) = root else {
            return false;
        };
        if !self.keeps(value, &|held| held == *root) {
            return false;
        }
        let (mut last, mut writes) = (0, after.len());
        for (at, statement) in after.iter().enumerate() {
            each_statement(statement, &mut |node| {
                each_named(node, &mut |named| last = if named == local { at + 1 } else { last });
                each_written(node, &mut |written| writes = if written == *root { writes.min(at) } else { writes });
            });
        }

        last <= writes
    }

    /// Which locals only ever hold what a parameter leads to, as one that walks a tree does. The caller holds the
    /// parameter, and nothing the function runs writes a field on the way, so each value stays held to its end.
    fn walks(&self, function: &Function, uses: &Uses) -> Vec<bool> {
        let count = function.locals.len();
        let mut walks: Vec<bool> = (0..count).map(|local| local >= function.parameters && !uses.jumps).collect();
        loop {
            let mut others = Vec::new();
            let held = |local: Local| walks[local.0] || (local.0 < function.parameters && self.fixed[local.0]);
            each_in(&function.body, &mut |node| {
                let (local, value) = match node {
                    Node::Expression(Expression::Assign(local, value)) => (local, value.as_ref()),
                    Node::Statement(Statement::Set(local, value)) => (local, value),
                    _ => return each_written(node, &mut |local| others.push(local)),
                };
                if !self.leads(value, &held) {
                    others.push(*local);
                }
            });
            let mut changed = false;
            for local in others {
                changed |= std::mem::replace(&mut walks[local.0], false);
            }
            if !changed {
                return walks;
            }
        }
    }

    /// Whether the expression reads what a local that `held` names leads to.
    fn leads(&self, expression: &Expression, held: &dyn Fn(Local) -> bool) -> bool {
        match expression {
            Expression::Assign(local, _) => held(*local),
            Expression::Fixed(..) => false,
            Expression::At(_, value) | Expression::Then(_, value) => self.leads(value, held),
            Expression::Conditional(_, then, otherwise) => self.leads(then, held) && self.leads(otherwise, held),
            _ => self.keeps(expression, held),
        }
    }

    /// Whether the local walks beside writes, so that what it is given is held elsewhere until it is read no more.
    pub(super) fn flows(&self, local: Local) -> bool {
        self.flows[local.0]
    }

    /// Whether the function writes the fields of a new object.
    pub(super) fn constructs(&self) -> bool {
        self.constructs
    }

    /// Whether a jump can run a body from its middle.
    pub(super) fn jumps(&self) -> bool {
        self.jumps
    }

    /// Whether the function catches what is thrown in it, and goes on.
    pub(super) fn catches(&self) -> bool {
        self.catches
    }

    /// Whether the local is written once, ahead of all that reads it.
    pub(super) fn is_fixed(&self, local: Local) -> bool {
        self.fixed[local.0]
    }

    pub(super) fn local(&self, local: Local) -> bool {
        self.locals[local.0]
    }

    /// Whether a call of the function runs no code but its own, and lets no object go.
    pub(super) fn is_quiet(&self, function: FunctionId) -> bool {
        self.quiet[function.0]
    }

    /// Whether the value of the expression is one that another holder keeps for as long as code that names it runs.
    pub(super) fn lends(&self, expression: &Expression) -> bool {
        self.keeps(expression, &|local| self.stays(local))
    }

    /// Whether another holder keeps the value of the expression until the operator that reads it is done, where the
    /// operator works out the operands `after` it first. `calls` says whether the operator runs code of the program's.
    pub(super) fn lends_beside(&self, expression: &Expression, after: &[&Expression], calls: bool) -> bool {
        let holds = |local: Local| self.stays(local) || !after.iter().any(|one| writes(one, local));
        let quiet = |function: FunctionId| self.quiet[function.0];

        self.keeps(expression, &holds)
            || (!calls
                && after.iter().all(|one| is_quiet_where(letters::part(one).unwrap_or(one), &quiet))
                && self.stands(expression, &holds))
    }

    /// Whether the local's value outlasts every read of it.
    fn stays(&self, local: Local) -> bool {
        self.locals[local.0] || self.fixed[local.0]
    }

    /// Whether what `expression` reads is kept by a local that `holds` says keeps its value.
    fn keeps(&self, expression: &Expression, holds: &dyn Fn(Local) -> bool) -> bool {
        match expression {
            Expression::Local(local) => holds(*local),
            Expression::Text(_)
            | Expression::Case(..)
            | Expression::Statics(_)
            | Expression::Null(_)
            | Expression::Fixed(..) => true,
            // A constructor is still writing the fields of its object.
            Expression::Field(object, class, index) => {
                !self.constructs && !self.written.contains(&(class.0, *index)) && self.keeps(object, holds)
            }
            // The index is worked out after the list.
            Expression::Index(list, index, _) => {
                self.keeps(list, &|local| holds(local) && (self.stays(local) || !writes(index, local)))
            }
            Expression::Held(list, address, _) => is_quiet(address) && self.keeps(list, holds),
            Expression::EntryKey(table, ..) | Expression::EntryValue(table, ..) => self.keeps(table, holds),
            // An object that is a key runs its own code as the table looks for it.
            Expression::Lookup(table, key, kind, value) => {
                *kind != Type::Object
                    && value.is_counted()
                    && self.keeps(table, &|local| holds(local) && (self.stays(local) || !writes(key, local)))
            }
            Expression::Assign(local, _) => self.stays(*local),
            Expression::At(_, value) | Expression::Then(_, value) => self.keeps(value, holds),
            Expression::Conditional(_, then, otherwise) => self.keeps(then, holds) && self.keeps(otherwise, holds),
            _ => false,
        }
    }

    /// As [`Self::keeps`], while no other code runs, so what a field holds stays there too.
    fn stands(&self, expression: &Expression, holds: &dyn Fn(Local) -> bool) -> bool {
        match expression {
            Expression::Field(object, ..) => self.stands(object, holds),
            Expression::Index(list, index, _) => is_quiet(index) && self.stands(list, holds),
            Expression::At(_, value) => self.stands(value, holds),
            _ => self.keeps(expression, holds),
        }
    }

    /// Adds each local that the node gives a value it holds itself.
    fn owns(&self, node: Node<'_>, parameters: usize, owned: &mut Vec<Local>) {
        // A parameter is its caller's only until it is given another value.
        let set =
            |local: &Local, value: &Expression| local.0 < parameters || !(self.flows[local.0] || self.lends(value));
        match node {
            Node::Expression(Expression::Assign(local, value)) if set(local, value) => owned.push(*local),
            Node::Expression(Expression::Replace(local, _) | Expression::Address(local)) => owned.push(*local),
            Node::Expression(Expression::Parsed(_, _, read, problems)) => owned.extend([*read, *problems]),
            Node::Expression(Expression::TypedJson(_, _, read)) => owned.push(*read),
            Node::Expression(Expression::Mutate(_, place, ..)) => owned.extend(local_of(place)),
            Node::Expression(Expression::Put(place, ..) | Expression::Remove(place, ..)) => {
                owned.extend(local_of(place));
            }
            Node::Expression(Expression::SetElement(place, ..)) => owned.extend(local_of(place)),
            Node::Statement(Statement::Set(local, value)) if set(local, value) => owned.push(*local),
            Node::Statement(Statement::Start(local) | Statement::Resume(local)) => owned.push(*local),
            Node::Statement(Statement::Global(globals)) => owned.extend(globals.iter().map(|(_, local)| *local)),
            Node::Statement(Statement::ForEach { array, key, value, .. }) => {
                owned.extend([Some(*array), *key, Some(*value)].into_iter().flatten());
            }
            Node::Statement(Statement::Try { catches, .. }) => {
                owned.extend(catches.iter().filter_map(|catch| catch.local));
            }
            Node::Statement(
                Statement::Clear(place)
                | Statement::Append(place, _)
                | Statement::ArraySet(place, ..)
                | Statement::ArrayPush(place, _)
                | Statement::ArrayIncrement(place, _),
            ) => owned.extend(local_of(place)),
            _ => {}
        }
    }
}

/// How many of the statements run before one that may give the list in the local another holder, where any of those
/// writes it. A new list has one holder until then. The statements follow the one that made it.
pub(super) fn alone_for(statements: &[Statement], local: Local) -> Option<usize> {
    let mut writes = false;
    let ends = statements.iter().position(|statement| {
        let (mut named, mut read, mut other) = (0usize, 0usize, false);
        each_statement(statement, &mut |node| match node {
            Node::Expression(Expression::Local(held)) => named += usize::from(*held == local),
            Node::Expression(Expression::Index(list, ..) | Expression::Count(list)) => {
                read += usize::from(without_site(list) == &Expression::Local(local));
            }
            Node::Expression(Expression::SetElement(place, ..) | Expression::Mutate(_, place, ..))
                if **place == Place::Local(local) =>
            {
                writes = true;
            }
            Node::Statement(Statement::Append(Place::Local(held), _)) if *held == local => writes = true,
            _ => each_written(node, &mut |held| other |= held == local),
        });

        other || named != read
    });

    writes.then_some(ends.unwrap_or(statements.len())).filter(|&count| count > 0)
}

/// The lists a loop writes in every turn that have one holder in all of it once they have one before it: the loop only
/// reads and writes their elements and counts them, so nothing else in it comes to hold one.
pub(super) fn written_alone(condition: &Expression, body: &[Statement], step: &[Statement]) -> Vec<Local> {
    let mut written = Vec::new();
    for statement in body {
        match statement {
            Statement::Evaluate(value) | Statement::Set(_, value) => sets_element(value, &mut written),
            Statement::Append(Place::Local(local), _) => written.push(*local),
            Statement::Line(_) => {}
            // What follows may not run in every turn.
            _ => {
                let mut leaves = false;
                each_statement(statement, &mut |node| {
                    leaves |= matches!(
                        node,
                        Node::Statement(Statement::Break(_) | Statement::Continue(_) | Statement::Return(_))
                    );
                });
                if leaves {
                    break;
                }
            }
        }
    }
    written.sort_unstable_by_key(|local| local.0);
    written.dedup();
    written.retain(|&local| {
        let (mut named, mut read) = (0usize, 0usize);
        let mut found = |node: Node<'_>| {
            let list = match node {
                Node::Expression(Expression::Local(held)) => {
                    named += usize::from(*held == local);
                    None
                }
                Node::Expression(Expression::Index(list, ..) | Expression::Count(list)) => Some(list),
                Node::Expression(Expression::SetElement(..)) | Node::Statement(Statement::Append(..)) => None,
                _ => {
                    each_written(node, &mut |other| named += usize::from(other == local));
                    None
                }
            };
            read += usize::from(list.is_some_and(|list| without_site(list) == &Expression::Local(local)));
        };
        each(condition, &mut found);
        each_in(body, &mut found);
        each_in(step, &mut found);

        named == read
    });

    written
}

/// Adds the local whose element the expression sets, whenever it is worked out.
fn sets_element(expression: &Expression, written: &mut Vec<Local>) {
    match expression {
        Expression::At(_, value) => sets_element(value, written),
        Expression::Then(one, two) => {
            sets_element(one, written);
            sets_element(two, written);
        }
        Expression::SetElement(place, ..) => {
            if let Place::Local(local) = place.as_ref() {
                written.push(*local);
            }
        }
        _ => {}
    }
}

/// Whether the expression makes the `List` it gives, which nothing else holds yet.
pub(super) fn makes_list(expression: &Expression) -> bool {
    match without_site(expression) {
        Expression::List(..) => true,
        Expression::Runtime(symbol, ..) => ROOMS.iter().any(|made| symbol.starts_with(made)),
        _ => false,
    }
}

pub(super) fn without_site(expression: &Expression) -> &Expression {
    match expression {
        Expression::At(_, value) => without_site(value),
        _ => expression,
    }
}

/// What the functions start with that make a new list with room for what a loop adds to it.
pub(super) const ROOMS: [&str; 4] = ["sharp_list_room_", "sharp_list_most_", "sharp_list_counted_", "sharp_list_some_"];

/// Whether working the expression out can write the local.
pub(super) fn writes(expression: &Expression, local: Local) -> bool {
    let mut found = false;
    each(expression, &mut |node| each_written(node, &mut |written| found |= written == local));

    found
}

/// Whether working the expression out runs no code but its own and lets no object go.
pub(super) fn is_quiet(expression: &Expression) -> bool {
    is_quiet_where(expression, &|_| false)
}

/// As [`is_quiet`], where the functions that `quiet` names run no code but theirs and let no object go.
fn is_quiet_where(expression: &Expression, quiet: &dyn Fn(FunctionId) -> bool) -> bool {
    let all = |values: &[&Expression]| values.iter().all(|value| is_quiet_where(value, quiet));
    // The list that a list of lists holds is only read for what is asked of it.
    let is_row = |value: &Expression| match without_site(value) {
        Expression::Index(rows, index, Type::List(_)) => all(&[rows, index]),
        value => all(&[value]),
    };
    match expression {
        Expression::Int(_)
        | Expression::Float(_)
        | Expression::Bool(_)
        | Expression::Text(_)
        | Expression::Null(_)
        | Expression::Local(_) => true,
        Expression::Unary(_, value)
        | Expression::At(_, value)
        | Expression::Field(value, ..)
        | Expression::Size(value)
        | Expression::TextLength(value)
        | Expression::Number(value, _)
        | Expression::IsNull(value)
        | Expression::Some(value)
        | Expression::Unwrap(value)
        | Expression::IntToFloat(value)
        | Expression::FloatToInt(value) => all(&[value]),
        Expression::Count(list) => is_row(list),
        Expression::Numbers(_, values) => all(&values.iter().collect::<Vec<_>>()),
        Expression::Binary(_, kind, one, two) => !kind.is_counted() && all(&[one, two]),
        Expression::Index(list, index, kind) => !kind.is_counted() && is_row(list) && all(&[index]),
        Expression::And(one, two) | Expression::Or(one, two) | Expression::Within(one, two) => all(&[one, two]),
        Expression::Conditional(one, two, three) => all(&[one, two, three]),
        Expression::Call(function, given) => quiet(*function) && all(&given.iter().collect::<Vec<_>>()),
        _ => false,
    }
}

/// Which functions run no code but theirs, or that of another such one, and let no object go: each only works a number
/// out. What a field holds stays there while one runs.
pub(super) fn quiet(program: &Program) -> Vec<bool> {
    let mut quiet: Vec<bool> = program
        .functions
        .iter()
        .map(|function| {
            let has_number = function.returns.is_some_and(|kind| !kind.is_counted());

            has_number && !function.asynchronous && function.yields.is_none()
        })
        .collect();
    loop {
        let calls = |function: FunctionId| quiet[function.0];
        let next: Vec<bool> = (program.functions.iter().enumerate())
            .map(|(id, function)| quiet[id] && are_quiet(&function.body, function, &calls))
            .collect();
        if next == quiet {
            return quiet;
        }
        quiet = next;
    }
}

fn are_quiet(statements: &[Statement], function: &Function, calls: &dyn Fn(FunctionId) -> bool) -> bool {
    let is_quiet = |value: &Expression| is_quiet_where(value, calls);
    let are = |statements: &[Statement]| are_quiet(statements, function, calls);
    statements.iter().all(|statement| match statement {
        Statement::Line(_)
        | Statement::Instance
        | Statement::Shown(_)
        | Statement::Break(_)
        | Statement::Continue(_)
        | Statement::Return(None) => true,
        Statement::Set(local, value) => !function.locals[local.0].is_counted() && is_quiet(value),
        Statement::Evaluate(value) | Statement::Return(Some(value)) => is_quiet(value),
        Statement::If { condition, then, otherwise } => is_quiet(condition) && are(then) && are(otherwise),
        Statement::Loop { condition, body, step, .. } => is_quiet(condition) && are(body) && are(step),
        _ => false,
    })
}

/// Calls `found` with each local the node itself writes.
pub(super) fn each_written(node: Node<'_>, found: &mut dyn FnMut(Local)) {
    match node {
        Node::Expression(Expression::Assign(local, _) | Expression::Replace(local, _) | Expression::Address(local))
        | Node::Statement(Statement::Set(local, _) | Statement::Start(local) | Statement::Resume(local)) => {
            found(*local);
        }
        Node::Expression(Expression::TypedJson(_, _, read)) => found(*read),
        Node::Expression(Expression::NextEntry(_, place)) => found(*place),
        Node::Expression(Expression::Parsed(_, _, read, problems)) => {
            found(*read);
            found(*problems);
        }
        Node::Expression(
            Expression::Mutate(_, place, ..)
            | Expression::Put(place, ..)
            | Expression::Remove(place, ..)
            | Expression::SetElement(place, ..),
        ) => {
            if let Some(local) = local_of(place) {
                found(local);
            }
        }
        Node::Statement(
            Statement::Clear(place)
            | Statement::Append(place, _)
            | Statement::ArraySet(place, ..)
            | Statement::ArrayPush(place, _)
            | Statement::ArrayIncrement(place, _),
        ) => {
            if let Some(local) = local_of(place) {
                found(local);
            }
        }
        Node::Statement(Statement::Global(globals)) => {
            for (_, local) in globals {
                found(*local);
            }
        }
        Node::Statement(Statement::ForEach { array, key, value, .. }) => {
            for local in [Some(*array), *key, Some(*value)].into_iter().flatten() {
                found(local);
            }
        }
        Node::Statement(Statement::Try { catches, .. }) => {
            for local in catches.iter().filter_map(|catch| catch.local) {
                found(local);
            }
        }
        _ => {}
    }
}

/// Calls `found` with each local the node itself reads or writes.
pub(super) fn each_named(node: Node<'_>, found: &mut dyn FnMut(Local)) {
    if let Node::Expression(
        Expression::Local(local)
        | Expression::Valid(local)
        | Expression::Current(local, _)
        | Expression::EntryKey(_, local, _)
        | Expression::EntryValue(_, local, _),
    ) = node
    {
        found(*local);
    }
    each_written(node, found);
}

/// Calls `found` with each local that may hold the value of the expression for its reader, as [`Lender::keeps`] has it.
pub(super) fn lent_by(expression: &Expression, found: &mut dyn FnMut(Local)) {
    match expression {
        Expression::Local(local) => found(*local),
        Expression::Field(holder, ..)
        | Expression::Index(holder, ..)
        | Expression::Held(holder, ..)
        | Expression::EntryKey(holder, ..)
        | Expression::EntryValue(holder, ..)
        | Expression::Lookup(holder, ..)
        | Expression::At(_, holder)
        | Expression::Then(_, holder) => lent_by(holder, found),
        Expression::Assign(local, value) => {
            found(*local);
            lent_by(value, found);
        }
        Expression::Conditional(_, then, otherwise) => {
            lent_by(then, found);
            lent_by(otherwise, found);
        }
        _ => {}
    }
}

/// Where a body names each local, counted in the order the body is written.
struct Uses {
    /// The first and the last place that names each.
    spans: Vec<Option<(usize, usize)>>,
    writes: Vec<usize>,
    /// The place of the last write that sets each, and where the code that runs with it ends.
    sets: Vec<Option<(usize, usize)>>,
    /// Whether a jump can run a body from its middle.
    jumps: bool,
}

impl Uses {
    fn of(function: &Function) -> Self {
        let count = function.locals.len();
        let mut uses = Self { spans: vec![None; count], writes: vec![0; count], sets: vec![None; count], jumps: false };
        let mut place = 0;
        // The locals that code still open sets.
        let mut lists: Vec<Vec<usize>> = Vec::new();
        each_in(&function.body, &mut |node| {
            place += 1;
            let set = match node {
                Node::Statement(Statement::Set(local, _)) => Some(*local),
                Node::Expression(Expression::Assign(local, _)) => Some(*local),
                _ => None,
            };
            if let Some(local) = set {
                uses.sets[local.0] = Some((place, place));
                if let Some(list) = lists.last_mut() {
                    list.push(local.0);
                }
            }
            match node {
                Node::Begin => lists.push(Vec::new()),
                Node::End => {
                    for local in lists.pop().into_iter().flatten() {
                        if let Some((_, end)) = &mut uses.sets[local] {
                            *end = place;
                        }
                    }
                }
                Node::Statement(Statement::Label(_)) => uses.jumps = true,
                _ => {}
            }
            let mut name = |local: Local| uses.spans[local.0].get_or_insert((place, place)).1 = place;
            each_named(node, &mut name);
            each_written(node, &mut |local| uses.writes[local.0] += 1);
        });

        uses
    }

    /// Whether the local is written once, ahead of each place that names it, in code that runs from there to its end. A
    /// parameter that nothing writes is fixed too.
    fn is_fixed(&self, local: usize, parameters: usize) -> bool {
        if local < parameters {
            return self.writes[local] == 0;
        }
        let (Some((first, last)), Some((at, end))) = (self.spans[local], self.sets[local]) else {
            return false;
        };

        !self.jumps && self.writes[local] == 1 && first == at && last <= end
    }
}

/// The local a change of the place changes, or none for a place in a field.
fn local_of(place: &Place) -> Option<Local> {
    match place {
        Place::Local(local) => Some(*local),
        Place::Field(..) => None,
        Place::Element(outer, _) => local_of(outer),
    }
}

/// Which functions have so little code, or so few calls, that the program grows little where each call becomes the code.
pub(super) fn grow_little(program: &Program) -> Vec<bool> {
    let mut sizes = vec![0usize; program.functions.len()];
    let mut calls = vec![0usize; program.functions.len()];
    for (function, size) in program.functions.iter().zip(&mut sizes) {
        each_in(&function.body, &mut |node| match node {
            Node::Expression(Expression::At(..)) | Node::Begin | Node::End | Node::Statement(Statement::Line(_)) => {}
            node => {
                *size += 1;
                if let Node::Expression(Expression::Call(called, _) | Expression::New(_, called, _)) = node {
                    calls[called.0] += 1;
                }
            }
        });
    }

    sizes.iter().zip(calls).map(|(size, calls)| calls > 1 && size * (calls - 1) <= 120).collect()
}

/// Whether the function has so little code that a call of it costs more than the code.
pub(super) fn is_small(function: &Function) -> bool {
    size(function) <= 40
}

/// How much code the function has, as the statements and the expressions of it.
pub(super) fn size(function: &Function) -> usize {
    let mut size = 0;
    each_in(&function.body, &mut |node| {
        size += match node {
            Node::Expression(Expression::At(..)) | Node::Begin | Node::End | Node::Statement(Statement::Line(_)) => 0,
            Node::Statement(Statement::Loop { .. } | Statement::Try { .. }) => 40,
            _ => 1,
        };
    });

    size
}

/// Whether the expression reads what is at the place, which is a local or a field of what a local holds.
pub(super) fn reads(expression: &Expression, place: &Place) -> bool {
    match (without_site(expression), place) {
        (Expression::Local(local), Place::Local(held)) => local == held,
        (Expression::Field(object, class, index), Place::Field(held, of, at)) => {
            class == of && index == at && without_site(object) == without_site(held)
        }
        _ => false,
    }
}

/// Whether `value` is a number worked out from what the table holds at `key`, and from nothing that changes either. Where
/// looking for an object as a key can throw, as `keys_throw` says, one is never such a key.
pub(super) fn updates(table: &Place, key: &Expression, value: &Expression, (kind, keys_throw): (Type, bool)) -> bool {
    let key = without_site(key);
    let holder = match table {
        Place::Local(local) => Some(*local),
        Place::Field(object, ..) => match without_site(object) {
            Expression::Local(local) => Some(*local),
            Expression::Statics(_) => None,
            _ => return false,
        },
        Place::Element(..) => return false,
    };
    let held = match key {
        // The text of a character that is held as its number.
        Expression::Runtime(letters::TEXT, _, number) => number.first().map(without_site),
        // The case of an enum that is held as its number.
        Expression::Index(cases, number, Type::Object) if matches!(**cases, Expression::Fixed(..)) => {
            Some(without_site(number))
        }
        key => Some(key),
    };
    let stays = match held {
        Some(Expression::Local(local)) => Some(*local) != holder,
        Some(Expression::Int(_) | Expression::Text(_) | Expression::Case(..)) => true,
        _ => false,
    };
    if !stays || !(matches!(kind, Type::Int | Type::Text) || kind == Type::Object && !keys_throw) {
        return false;
    }
    let (mut found, mut plain) = (0, true);
    each(value, &mut |node| {
        plain &= match node {
            Node::Expression(Expression::Lookup(of, at, _, held)) => {
                let same = reads(of, table) && without_site(at) == key;
                found += usize::from(same);
                same && matches!(held, Type::Int | Type::Float | Type::Bool)
            }
            Node::Expression(Expression::Assign(local, _)) => {
                Some(*local) != holder && held != Some(&Expression::Local(*local))
            }
            Node::Expression(Expression::Binary(_, kind, ..)) => matches!(kind, Type::Int | Type::Float | Type::Bool),
            // No code but this function's own changes a table that a local holds, where it lies.
            Node::Expression(Expression::Call(..)) => matches!(table, Place::Local(_)),
            Node::Expression(Expression::Runtime(symbol, ..)) => only_reads(symbol),
            Node::Expression(
                Expression::At(..)
                | Expression::Fixed(..)
                | Expression::Case(..)
                | Expression::Null(Type::Object)
                | Expression::Unwrap(_)
                | Expression::IsNull(_)
                | Expression::Conditional(..)
                | Expression::IntToFloat(_)
                | Expression::Field(..)
                | Expression::Index(..)
                | Expression::Count(_)
                | Expression::Size(_)
                | Expression::TextLength(_)
                | Expression::Statics(_)
                | Expression::Local(_)
                | Expression::Text(_)
                | Expression::Int(_)
                | Expression::Float(_)
                | Expression::Bool(_),
            )
            | Node::Begin
            | Node::End => true,
            _ => false,
        };
    });

    plain && found == 1
}

/// Whether the function, whose place is `id`, calls itself where its caller waits for what it gives.
pub(super) fn calls_itself(function: &Function, id: usize) -> bool {
    let (mut calls, mut stays) = (false, function.asynchronous || function.yields.is_some());
    each_in(&function.body, &mut |node| match node {
        Node::Expression(Expression::Call(called, _)) => calls |= called.0 == id,
        // It keeps what it was called with, once for each call.
        Node::Statement(Statement::Frame(..)) => stays = true,
        _ => {}
    });

    calls && !stays
}

/// The functions that write the fields of a new object: each that a `new` calls, and each `__construct`, which the
/// one of a class below calls.
pub(super) fn constructors(program: &Program) -> BTreeSet<usize> {
    let mut found = BTreeSet::new();
    for (id, function) in program.functions.iter().enumerate() {
        if function.name.ends_with(b"::__construct") {
            found.insert(id);
        }
        each_in(&function.body, &mut |node| {
            if let Node::Expression(Expression::New(_, constructor, _)) = node {
                found.insert(constructor.0);
            }
        });
    }

    found
}

/// The functions of sharp/runtime that can write a property of an object by its name, or run code that does.
const WRITES_BY_NAME: [&str; 9] = [
    "sharp_property_set",
    "sharp_property_write",
    "sharp_eval",
    "sharp_include",
    "sharp_require",
    "sharp_library_row",
    "sharp_library_row_from",
    "sharp_callable_value",
    "sharp_unpack",
];

/// What the functions of sharp/runtime start with that work on texts and numbers, and run no code of the program's.
const ONLY_READS: [&str; 29] = [
    "sharp_letter_",
    "sharp_mb_",
    "sharp_int",
    "sharp_float_",
    "sharp_decimal_",
    "sharp_str",
    "sharp_substr",
    "sharp_trim",
    "sharp_ltrim",
    "sharp_rtrim",
    "sharp_implode",
    "sharp_explode",
    "sharp_number_format",
    "sharp_preg_match",
    "sharp_round",
    "sharp_time",
    "sharp_dechex",
    "sharp_hash_int",
    "sharp_hash_float",
    "sharp_hash_bool",
    "sharp_hash_text",
    "sharp_list_has_",
    "sharp_list_reversed_",
    "sharp_list_room_",
    "sharp_list_most_",
    "sharp_list_counted_",
    "sharp_list_some_",
    "sharp_order_",
    "sharp_text_",
];

/// Whether the function of sharp/runtime works on texts and numbers alone.
pub(super) fn only_reads(symbol: &str) -> bool {
    // These can warn, which runs the program's error handler.
    !matches!(symbol, "sharp_text_set_offset" | "sharp_text_undefined_key" | "sharp_text_int")
        && ONLY_READS.iter().any(|start| symbol.starts_with(start))
}

/// Whether some code of the program can write a property by its name.
fn writes_by_name(program: &Program) -> bool {
    let mut found = false;
    for function in &program.functions {
        each_in(&function.body, &mut |node| {
            found |= match node {
                Node::Expression(Expression::Named(..)) => true,
                Node::Expression(
                    Expression::Runtime(symbol, ..) | Expression::Given(symbol, ..) | Expression::Mutate(symbol, ..),
                ) => WRITES_BY_NAME.contains(symbol),
                _ => false,
            };
        });
    }

    found
}

/// Whether the expression makes the object it gives, which no other code can name yet.
fn makes(expression: &Expression) -> bool {
    match expression {
        Expression::New(..) | Expression::Allocate(_) | Expression::Copy(..) => true,
        Expression::At(_, value) | Expression::Initialize(value, ..) => makes(value),
        _ => false,
    }
}

/// What each function can write while it runs, itself or through what it calls, with the same field of each class above
/// and below the one the code names. The last is what any code can write.
pub(super) fn written(program: &Program, constructors: &BTreeSet<usize>) -> Vec<Written> {
    let functions = program.functions.len();
    let width = program.classes.iter().map(|class| class.methods.len()).max().unwrap_or_default();
    // One set for each function, then one for each method slot, which a call of the slot can run any method of, and one
    // for code the compiler can't name, which can write whatever any code writes.
    let anywhere = functions + width;
    let mut found = vec![Written::new(); anywhere + 1];
    let mut calls = vec![BTreeSet::new(); anywhere + 1];
    for class in &program.classes {
        for (slot, method) in class.methods.iter().enumerate() {
            calls[functions + slot].extend(method.map(|method| method.0));
        }
    }
    for (id, function) in program.functions.iter().enumerate() {
        // A constructor writes the fields of its own object, which nothing has lent yet.
        let constructs = constructors.contains(&id);
        let own = |object: &Expression| constructs && *object == Expression::Local(Local(0));
        let (writes, called) = (&mut found[id], &mut calls[id]);
        each_in(&function.body, &mut |node| {
            let place = match node {
                Node::Expression(Expression::Call(function, _) | Expression::Parallel(function, ..)) => {
                    called.insert(function.0);
                    None
                }
                Node::Expression(Expression::New(_, constructor, _)) => {
                    called.insert(constructor.0);
                    None
                }
                Node::Expression(Expression::Invoke(slot, ..)) => {
                    called.extend((*slot < width).then_some(functions + slot));
                    None
                }
                // The runtime runs the program's code by name, and a paused body runs beside this one.
                Node::Expression(Expression::Runtime(symbol, ..)) if only_reads(symbol) => None,
                Node::Expression(
                    Expression::Named(..)
                    | Expression::Runtime(..)
                    | Expression::Given(..)
                    | Expression::Mixed(..)
                    | Expression::Cast(..)
                    | Expression::Await(..)
                    | Expression::Wait(_)
                    | Expression::Begin(_)
                    | Expression::Poll(_),
                )
                | Node::Statement(Statement::Start(_) | Statement::Resume(_)) => {
                    called.insert(anywhere);
                    None
                }
                Node::Expression(Expression::SetField(object, class, index, _)) if !own(object) => {
                    writes.insert((class.0, *index));
                    None
                }
                Node::Expression(Expression::Initialize(object, class, values)) if !makes(object) => {
                    writes.extend(values.iter().map(|(index, _)| (class.0, *index)));
                    None
                }
                Node::Expression(
                    Expression::Mutate(_, place, ..)
                    | Expression::Put(place, ..)
                    | Expression::Remove(place, ..)
                    | Expression::SetElement(place, ..),
                ) => Some(place.as_ref()),
                Node::Statement(
                    Statement::Clear(place)
                    | Statement::Append(place, _)
                    | Statement::ArraySet(place, ..)
                    | Statement::ArrayPush(place, _)
                    | Statement::ArrayIncrement(place, _),
                ) => Some(place),
                _ => None,
            };
            let mut place = place;
            while let Some(held) = place {
                place = match held {
                    Place::Element(outer, _) => Some(outer.as_ref()),
                    Place::Field(_, class, index) => {
                        writes.insert((class.0, *index));
                        None
                    }
                    Place::Local(_) => None,
                };
            }
        });
    }
    if writes_by_name(program) {
        for (id, class) in program.classes.iter().enumerate() {
            let named = class.properties.iter().enumerate().filter(|(_, property)| !property.name.is_empty());
            found[anywhere].extend(named.map(|(index, _)| (id, index)));
        }
    }
    let related = |one: usize, other: usize| {
        let (one, other) = (&program.classes[one], &program.classes[other]);
        one.name == other.name || one.above.contains(&other.name) || other.above.contains(&one.name)
    };
    let every: Written = found.iter().flatten().copied().collect();
    let widened: BTreeMap<(usize, usize), Vec<(usize, usize)>> = every
        .iter()
        .map(|&(class, index)| {
            let classes = (0..program.classes.len()).filter(|&other| related(class, other));
            ((class, index), classes.map(|other| (other, index)).collect())
        })
        .collect();
    for writes in &mut found {
        *writes = writes.iter().flat_map(|field| widened[field].iter().copied()).collect();
    }
    found[anywhere] = widened.values().flatten().copied().collect();
    let mut grew = true;
    while grew {
        grew = false;
        for (node, edges) in calls.iter().enumerate() {
            for &edge in edges {
                let more: Vec<(usize, usize)> = found[edge].difference(&found[node]).copied().collect();
                grew |= !more.is_empty();
                found[node].extend(more);
            }
        }
    }
    let all = found.swap_remove(anywhere);
    found.truncate(functions);
    found.push(all);

    found
}

/// Which classes the cycle collector has to look at. [`mir::Class::cyclic`] says whose types lead back to them. An
/// object is made after what its constructor gives it, so objects that only their constructors write lead to older ones
/// alone, and a cycle takes a write of an object that other code can name.
///
/// [`mir::Class::cyclic`]: crate::mir::Class::cyclic
pub(super) fn cyclic(program: &Program, constructors: &BTreeSet<usize>, written: &Written) -> Vec<bool> {
    let mut late = written.clone();
    for &id in constructors {
        if gives_itself_away(program, constructors, id, &mut BTreeSet::new()) {
            each_in(&program.functions[id].body, &mut |node| {
                if let Node::Expression(Expression::SetField(object, class, index, _)) = node
                    && **object == Expression::Local(Local(0))
                {
                    late.insert((class.0, *index));
                }
            });
        }
    }
    // No object leads to the one that holds the statics of a class.
    let mut statics: BTreeSet<usize> = program.worker.iter().map(|worker| worker.kept.0).collect();
    for function in &program.functions {
        each_in(&function.body, &mut |node| {
            if let Node::Expression(Expression::Statics(class)) = node {
                statics.insert(class.0);
            }
        });
    }
    late.retain(|(class, index)| {
        let kind = program.classes[*class].fields.get(*index);

        !statics.contains(class) && kind.is_none_or(|kind| kind.may_hold_objects())
    });
    if late.is_empty() {
        return vec![false; program.classes.len()];
    }

    program
        .classes
        .iter()
        .enumerate()
        .map(|(id, class)| class.cyclic && class.leads.as_ref().is_none_or(|_| comes_back(program, id, &late)))
        .collect()
}

/// Whether the fields of a class lead back to it through a late one.
fn comes_back(program: &Program, class: usize, late: &Written) -> bool {
    let mut seen = BTreeSet::new();
    let mut pending = vec![(class, false)];
    while let Some((from, through)) = pending.pop() {
        for (field, to) in program.classes[from].leads.iter().flatten() {
            let through = through || late.contains(&(from, *field));
            if to.0 == class && through {
                return true;
            }
            if seen.insert((to.0, through)) {
                pending.push((to.0, through));
            }
        }
    }

    false
}

/// Whether the constructor lets other code name the object it is still writing.
fn gives_itself_away(program: &Program, constructors: &BTreeSet<usize>, id: usize, seen: &mut BTreeSet<usize>) -> bool {
    if !seen.insert(id) {
        return false;
    }
    let is_own = |object: &Expression| *object == Expression::Local(Local(0));
    let (mut named, mut kept) = (0usize, 0usize);
    let mut calls = Vec::new();
    each_in(&program.functions[id].body, &mut |node| {
        let object = match node {
            Node::Expression(Expression::Local(Local(0))) => {
                named += 1;
                None
            }
            Node::Expression(
                Expression::SetField(object, ..) | Expression::Field(object, ..) | Expression::IsWritten(object, ..),
            ) => Some(object.as_ref()),
            Node::Expression(Expression::Call(function, arguments)) if constructors.contains(&function.0) => {
                calls.push(function.0);
                arguments.first()
            }
            Node::Expression(
                Expression::Mutate(_, place, ..)
                | Expression::Put(place, ..)
                | Expression::Remove(place, ..)
                | Expression::SetElement(place, ..),
            ) => object_of(place),
            Node::Statement(Statement::Clear(place) | Statement::Append(place, _)) => object_of(place),
            _ => None,
        };
        kept += usize::from(object.is_some_and(is_own));
    });

    named != kept || calls.into_iter().any(|call| gives_itself_away(program, constructors, call, seen))
}

/// The object whose field the place is in, or none for a place in a local.
fn object_of(place: &Place) -> Option<&Expression> {
    match place {
        Place::Local(_) => None,
        Place::Field(object, ..) => Some(object),
        Place::Element(outer, _) => object_of(outer),
    }
}

/// A statement or an expression of a body.
#[derive(Clone, Copy)]
pub(super) enum Node<'body> {
    Statement(&'body Statement),
    Expression(&'body Expression),
    /// The start of code that runs from there to its end, or not at all.
    Begin,
    End,
}

/// Calls `found` on each statement and each expression of the statements, at any depth.
pub(super) fn each_in<'body>(statements: &'body [Statement], found: &mut dyn FnMut(Node<'body>)) {
    found(Node::Begin);
    for statement in statements {
        each_statement(statement, found);
    }
    found(Node::End);
}

pub(super) fn each_statement<'body>(statement: &'body Statement, found: &mut dyn FnMut(Node<'body>)) {
    found(Node::Statement(statement));
    match statement {
        Statement::Yield(value) | Statement::Set(_, value) | Statement::Evaluate(value) | Statement::Throw(value) => {
            each(value, found);
        }
        Statement::Frame(object, arguments) => {
            each(object, found);
            each(arguments, found);
        }
        Statement::Reframe(arguments) => each(arguments, found),
        Statement::Instance
        | Statement::Shown(_)
        | Statement::Start(_)
        | Statement::Resume(_)
        | Statement::End(_)
        | Statement::Label(_)
        | Statement::Goto(_)
        | Statement::Line(_)
        | Statement::Global(_)
        | Statement::Break(_)
        | Statement::Continue(_) => {}
        Statement::WriteLine(parts) | Statement::Respond(parts) => {
            for part in parts {
                if let Part::Int(value) | Part::Value(value) = part {
                    each(value, found);
                }
            }
        }
        Statement::If { condition, then, otherwise } => {
            each(condition, found);
            each_in(then, found);
            each_in(otherwise, found);
        }
        // In the order they first run.
        Statement::Loop { condition, body, step, test_first } => {
            if *test_first {
                each(condition, found);
            }
            each_in(body, found);
            each_in(step, found);
            if !test_first {
                each(condition, found);
            }
        }
        Statement::Return(value) => {
            if let Some(value) = value {
                each(value, found);
            }
        }
        Statement::Message(exception, message) => {
            each(exception, found);
            each(message, found);
        }
        Statement::Record { line, value, .. } => {
            each(line, found);
            each(value, found);
        }
        Statement::Clear(place) => each_place(place, found),
        Statement::Append(place, value)
        | Statement::ArrayPush(place, value)
        | Statement::ArrayIncrement(place, value) => {
            each_place(place, found);
            each(value, found);
        }
        Statement::ArraySet(place, key, value) => {
            each_place(place, found);
            each(key, found);
            each(value, found);
        }
        Statement::ForEach { body, .. } => each_in(body, found),
        Statement::Try { body, catches, finally } => {
            each_in(body, found);
            for catch in catches {
                each_in(&catch.body, found);
            }
            each_in(finally, found);
        }
    }
}

/// As [`each`], for an expression that does not run each time the code around it does.
fn each_apart<'body>(expression: &'body Expression, found: &mut dyn FnMut(Node<'body>)) {
    found(Node::Begin);
    each(expression, found);
    found(Node::End);
}

fn each_place<'body>(place: &'body Place, found: &mut dyn FnMut(Node<'body>)) {
    match place {
        Place::Local(_) => {}
        Place::Field(object, ..) => each(object, found),
        Place::Element(outer, index) => {
            each_place(outer, found);
            each(index, found);
        }
    }
}

pub(super) fn each<'body>(expression: &'body Expression, found: &mut dyn FnMut(Node<'body>)) {
    found(Node::Expression(expression));
    match expression {
        Expression::Int(_)
        | Expression::Float(_)
        | Expression::Bool(_)
        | Expression::Text(_)
        | Expression::Local(_)
        | Expression::Allocate(_)
        | Expression::Case(..)
        | Expression::Facts
        | Expression::Address(_)
        | Expression::Pause
        | Expression::Valid(_)
        | Expression::Current(..)
        | Expression::Statics(_)
        | Expression::Null(_) => {}
        Expression::Join(values)
        | Expression::Numbers(_, values)
        | Expression::New(_, _, values)
        | Expression::Invoke(_, _, values)
        | Expression::Call(_, values)
        | Expression::Runtime(_, _, values)
        | Expression::Given(_, _, values)
        | Expression::List(_, values)
        | Expression::Fixed(_, values) => {
            for value in values {
                each(value, found);
            }
        }
        Expression::IntToText(value)
        | Expression::Assign(_, value)
        | Expression::Replace(_, value)
        | Expression::Unary(_, value)
        | Expression::Copy(_, value)
        | Expression::Field(value, ..)
        | Expression::IsWritten(value, ..)
        | Expression::ClassOf(value)
        | Expression::Throw(value, _)
        | Expression::Await(value, _)
        | Expression::Wait(value)
        | Expression::Begin(value)
        | Expression::Poll(value)
        | Expression::Failed(value)
        | Expression::Taken(value, _)
        | Expression::Cancel(value)
        | Expression::Origin(value)
        | Expression::Exception(_, value)
        | Expression::ExceptionMessage(value)
        | Expression::ExceptionPrevious(value)
        | Expression::ExceptionClass(value)
        | Expression::Boxed(_, value)
        | Expression::Instance(value, ..)
        | Expression::Some(value)
        | Expression::Unwrap(value)
        | Expression::IsNull(value)
        | Expression::Collected(_, value)
        | Expression::Parsed(_, value, ..)
        | Expression::TypedJson(value, ..)
        | Expression::IsKind(_, value)
        | Expression::IsOf(_, value)
        | Expression::ThrownIs(_, value)
        | Expression::Unboxed(_, value)
        | Expression::Size(value)
        | Expression::Keys(value, _)
        | Expression::NextEntry(value, _)
        | Expression::EntryKey(value, ..)
        | Expression::EntryValue(value, ..)
        | Expression::Values(value, _)
        | Expression::Count(value)
        | Expression::At(_, value)
        | Expression::Called(_, value)
        | Expression::Gave(_, value)
        | Expression::IntToFloat(value)
        | Expression::ArrayCount(value)
        | Expression::TextLength(value)
        | Expression::Number(value, _)
        | Expression::Cast(_, value)
        | Expression::Checked(_, value, ..)
        | Expression::FloatToInt(value) => each(value, found),
        // The right side runs only where the left one does not decide.
        Expression::And(one, two) | Expression::Or(one, two) => {
            each(one, found);
            each_apart(two, found);
        }
        Expression::Then(one, two)
        | Expression::SetField(one, _, _, two)
        | Expression::Binary(_, _, one, two)
        | Expression::Within(one, two)
        | Expression::Caused(one, two)
        | Expression::Kept(one, two)
        | Expression::InstanceOf(one, two)
        | Expression::ListJoin(_, one, two)
        | Expression::Index(one, two, _)
        | Expression::Held(one, two, _)
        | Expression::Find(one, two, _)
        | Expression::Lookup(one, two, ..)
        | Expression::Has(one, two, _)
        | Expression::ArrayGet(one, two)
        | Expression::ArrayIsset(one, two)
        | Expression::Mixed(_, one, two) => {
            each(one, found);
            each(two, found);
        }
        Expression::Conditional(one, two, three) => {
            each(one, found);
            each_apart(two, found);
            each_apart(three, found);
        }
        Expression::Initialize(object, _, values) => {
            each(object, found);
            for (_, value) in values {
                each(value, found);
            }
        }
        Expression::Parallel(_, values, count) => {
            for value in values {
                each(value, found);
            }
            each(count, found);
        }
        Expression::Mutate(_, place, values, _) => {
            each_place(place, found);
            for value in values {
                each(value, found);
            }
        }
        Expression::Named(name, values) => {
            each(name, found);
            for value in values {
                each(value, found);
            }
        }
        Expression::Around(before, value, after) => {
            // The three run one after another, so they are one list.
            found(Node::Begin);
            for statement in before {
                each_statement(statement, found);
            }
            each(value, found);
            for statement in after {
                each_statement(statement, found);
            }
            found(Node::End);
        }
        Expression::Leave(statement, _) => each_statement(statement, found),
        Expression::SetElement(place, index, value) => {
            each_place(place, found);
            each(index, found);
            each(value, found);
        }
        Expression::Table { entries, .. } => {
            for (key, value) in entries {
                each(key, found);
                if let Some(value) = value {
                    each(value, found);
                }
            }
        }
        Expression::Put(place, key, value, _) => {
            each_place(place, found);
            each(key, found);
            if let Some(value) = value {
                each(value, found);
            }
        }
        Expression::Remove(place, key, _) => {
            each_place(place, found);
            each(key, found);
        }
        Expression::ArrayOf(items) => {
            for item in items {
                match item {
                    Item::Next(value) | Item::Spread(value) => each(value, found),
                    Item::At(key, value) => {
                        each(key, found);
                        each(value, found);
                    }
                }
            }
        }
    }
}
