//! The locals that go along the objects of the heap, such as the `at` of `at = at.next`, and count none of them.
//!
//! What the caller passes stays held until the function returns, and so does all that can be reached from there, until
//! something writes a field or a list on the way. So a local that is only ever given what is read from there needs no
//! holder, where it is not read again after such a write. The same holds of what a local of the function holds, until
//! that local is written. [`super::borrow`] lends what no write of the function can take away at all, and this finds the
//! locals whose reads all come before one.

use mago_hash::HashMap;
use mago_hash::HashSet;

use super::borrow::Written;
use super::borrow::changed_by;
use super::ends::reads_after;
use super::ends::set_by;
use crate::mir::Binary;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::mir::Unary;
use crate::walk::Node;
use crate::walk::each;
use crate::walk::each_in;

/// Which code can take an object from what holds it.
pub(super) struct Kills {
    functions: Vec<bool>,
    /// Whether a method of each slot can.
    slots: Vec<bool>,
    /// The fields that hold what is counted, of each class.
    counted: Vec<Vec<bool>>,
    /// The fields that each function writes, and those that a method of each slot does.
    written: Vec<Written>,
    called: Vec<Written>,
    /// Whether another class has the fields of each class too.
    shares: Vec<bool>,
    /// Whether an object can run code as it is let go of, which can write any field.
    destructs: bool,
}

/// The fields that a piece of code writes, or none where it can write any.
pub(super) type Changes = Option<Written>;

impl Kills {
    pub(super) fn of(program: &Program, written: &[Written]) -> Self {
        let counted: Vec<Vec<bool>> =
            program.classes.iter().map(|class| class.fields.iter().map(|kind| kind.is_counted()).collect()).collect();
        let takes = |&(class, index): &(usize, usize)| counted[class].get(index).copied().unwrap_or(true);
        let functions: Vec<bool> = written.iter().map(|written| written.iter().any(takes)).collect();
        let width = program.classes.iter().map(|class| class.methods.len()).max().unwrap_or_default();
        let methods = |slot: usize| program.classes.iter().filter_map(move |class| class.methods.get(slot).copied()?);
        let slots = (0..width).map(|slot| methods(slot).any(|method| functions[method.0])).collect();
        let called = (0..width).map(|slot| methods(slot).flat_map(|method| &written[method.0]).copied().collect());
        let called = called.collect();
        let is_above = |name: &Vec<u8>| program.classes.iter().any(|class| class.above.contains(name));
        let shares = program.classes.iter().map(|class| !class.above.is_empty() || is_above(&class.name)).collect();

        let destructs = program.classes.iter().any(|class| class.destructs);

        Self { functions, slots, counted, written: written.to_vec(), called, shares, destructs }
    }

    /// Whether code that writes the fields can write this one, which a class above or below may name as its own.
    pub(super) fn is_among(&self, changes: &Changes, class: usize, index: usize) -> bool {
        let shares = |of: usize| self.shares.get(of).copied().unwrap_or(true);

        self.destructs
            || changes.as_ref().is_none_or(|changes| {
                changes.iter().any(|&(of, at)| at == index && (of == class || shares(of) && shares(class)))
            })
    }

    /// Adds the fields that the node writes.
    pub(super) fn add(&self, node: Node<'_>, changes: &mut Changes) {
        let Some(found) = changes else {
            return;
        };
        let mut place = node.changes();
        while let Some(Place::Element(outer, _)) = place {
            place = Some(outer);
        }
        if let Some(place) = place {
            if let Place::Field(_, class, index) = place {
                found.insert((class.0, *index));
            }
            return;
        }
        match node {
            Node::Expression(Expression::SetField(_, class, index, _)) => _ = found.insert((class.0, *index)),
            Node::Expression(
                Expression::Call(function, _)
                | Expression::New(_, function, _)
                | Expression::Value(_, function, _)
                | Expression::Sorted(function, ..)
                | Expression::Ranked(function, ..),
            ) => found.extend(self.written[function.0].iter().copied()),
            Node::Expression(Expression::Invoke(slot, ..)) if let Some(called) = self.called.get(*slot) => {
                found.extend(called.iter().copied());
            }
            node if self.node(node) => *changes = None,
            _ => {}
        }
    }

    fn node(&self, node: Node<'_>) -> bool {
        let of = |place: &Place| {
            let mut place = place;
            while let Place::Element(outer, _) = place {
                place = outer;
            }

            matches!(place, Place::Field(..))
        };
        match node {
            Node::Entered | Node::Left => false,
            Node::Expression(expression) => match expression {
                Expression::SetField(_, class, index, _) => self.counted[class.0][*index],
                Expression::Initialize(object, ..) => !matches!(**object, Expression::Allocate(_)),
                Expression::Mutate(_, place, ..)
                | Expression::Put(place, ..)
                | Expression::Remove(place, ..)
                | Expression::Take(place, ..)
                | Expression::SetElement(place, ..) => of(place),
                Expression::Call(function, _)
                | Expression::New(_, function, _)
                | Expression::Value(_, function, _)
                | Expression::Sorted(function, ..) => self.functions[function.0],
                Expression::Invoke(slot, ..) => self.slots.get(*slot).copied().unwrap_or(true),
                Expression::Runtime(symbol, ..) | Expression::Given(symbol, ..) => !super::borrow::is_plain(symbol),
                Expression::Parallel(..)
                | Expression::Named(..)
                | Expression::Mixed(..)
                | Expression::Cast(..)
                | Expression::Await(..)
                | Expression::Wait(_)
                | Expression::Begin(_)
                | Expression::Poll(_)
                | Expression::Around(..)
                | Expression::Leave(..)
                | Expression::Called(..)
                | Expression::Gave(..)
                | Expression::Parsed(..)
                | Expression::Cancel(_)
                | Expression::Taken(..) => true,
                _ => false,
            },
            Node::Statement(statement) => match statement {
                Statement::Append(place, _) | Statement::Clear(place, _) => of(place),
                Statement::Set(..)
                | Statement::Evaluate(_)
                | Statement::If { .. }
                | Statement::Loop { .. }
                | Statement::Return(_)
                | Statement::Throw(_)
                | Statement::Break(_)
                | Statement::Continue(_)
                | Statement::Line(_)
                | Statement::Shown(_)
                | Statement::Inline(_)
                | Statement::Instance
                | Statement::Write(_)
                | Statement::WriteLine(_)
                | Statement::Respond(_)
                | Statement::Try { .. } => false,
                _ => true,
            },
        }
    }

    fn within(&self, expression: &Expression) -> bool {
        let mut kills = false;
        each(expression, &mut |node| kills |= self.node(node));

        kills
    }
}

/// The locals of the function that count nothing. `lent` says which parameters the caller holds.
pub(super) fn steady(function: &Function, lent: &[bool], kills: &Kills) -> HashSet<Local> {
    let mut found: HashSet<Local> = (function.parameters..function.locals.len())
        .map(Local)
        .filter(|local| function.locals[local.0].is_counted())
        .collect();
    if found.is_empty() || function.asynchronous || function.yields.is_some() {
        return HashSet::default();
    }
    let mut held: HashSet<Local> = (0..function.parameters).map(Local).filter(|local| lent[local.0]).collect();
    let mut known = true;
    let mut given: Vec<(Local, &Expression)> = Vec::new();
    each_in(&function.body, &mut |node| match node {
        Node::Statement(Statement::Set(local, value)) => {
            given.push((*local, value));
            held.remove(local);
        }
        Node::Expression(Expression::Assign(local, value)) => {
            given.push((*local, value));
            held.remove(local);
        }
        Node::Statement(
            Statement::Frame(..)
            | Statement::Global(_)
            | Statement::Label(_)
            | Statement::Goto(_)
            | Statement::ForEach { .. },
        )
        | Node::Expression(Expression::Address(_)) => known = false,
        node => changed_by(node, &mut |local| {
            found.remove(&local);
            held.remove(&local);
        }),
    });
    let given: Vec<_> = given.into_iter().filter(|(local, _)| function.locals[local.0].is_counted()).collect();
    if !known {
        return HashSet::default();
    }
    // One that is given nothing holds nothing, and one that reads nothing from the heap is better off as it was.
    let reads = |(_, value): &&(Local, &Expression)| !matches!(value, Expression::Null(_));
    let some: HashSet<Local> = given.iter().filter(reads).map(|(local, _)| *local).collect();
    found.retain(|local| some.contains(local));
    settle(&mut found, &given);
    if found.is_empty() {
        return found;
    }
    for local in taken_away(function, kills) {
        found.remove(&local);
    }
    settle(&mut found, &given);
    let changes = changes(function);
    loop {
        let others: Vec<Local> = found
            .iter()
            .copied()
            .filter(|local| is_changed(*local, &function.locals, &found, &held, &given, &changes))
            .collect();
        if others.is_empty() {
            return found;
        }
        for local in others {
            found.remove(&local);
        }
        settle(&mut found, &given);
    }
}

/// A statement that writes locals, and the locals that are read after it, or by it once it wrote.
struct Change {
    writes: HashSet<Local>,
    read: HashSet<Local>,
}

fn changes(function: &Function) -> Vec<Change> {
    let after = reads_after(function);
    let mut changes = Vec::new();
    each_in(&function.body, &mut |node| {
        let Node::Statement(statement) = node else {
            return;
        };
        let mut writes = HashSet::default();
        let mut write = |local: Local| _ = writes.insert(local);
        match statement {
            Statement::If { condition, .. } | Statement::Loop { condition, .. } => {
                each(condition, &mut |node| changed_by(node, &mut write));
            }
            Statement::Try { catches, .. } => catches.iter().filter_map(|caught| caught.local).for_each(write),
            _ => each_in(std::slice::from_ref(statement), &mut |node| changed_by(node, &mut write)),
        }
        if writes.is_empty() {
            return;
        }
        let mut read: HashSet<Local> =
            after.get(&std::ptr::from_ref(statement)).into_iter().flatten().copied().collect();
        // A statement that only sets one local has read all it reads by then.
        if writes.len() > 1 || set_by(statement).is_none() {
            each_in(std::slice::from_ref(statement), &mut |node| {
                if let Node::Expression(Expression::Local(local)) = node {
                    read.insert(*local);
                }
            });
        }
        changes.push(Change { writes, read });
    });

    changes
}

/// Whether the local is read after a local of the function that holds what it was given is written, or is only another
/// name of such a one, which can hand its holder over.
fn is_changed(
    local: Local,
    locals: &[Type],
    found: &HashSet<Local>,
    held: &HashSet<Local>,
    given: &[(Local, &Expression)],
    changes: &[Change],
) -> bool {
    let mut holders = HashSet::default();
    let mut seen: HashSet<Local> = HashSet::from_iter([local]);
    let mut pending = vec![local];
    while let Some(of) = pending.pop() {
        for (_, value) in given.iter().filter(|(to, _)| *to == of) {
            each(value, &mut |node| {
                if let Node::Expression(Expression::Local(from)) = node
                    && locals[from.0].is_counted()
                    && seen.insert(*from)
                {
                    if found.contains(from) {
                        pending.push(*from);
                    } else if !held.contains(from) {
                        holders.insert(*from);
                    }
                }
            });
        }
    }
    let is_name = |value: &Expression| match bare(value) {
        Expression::Local(from) => !found.contains(from) && !held.contains(from),
        Expression::Null(_) => true,
        _ => false,
    };

    given.iter().filter(|(to, _)| *to == local).all(|(_, value)| is_name(value))
        || changes.iter().any(|change| change.read.contains(&local) && !change.writes.is_disjoint(&holders))
}

fn bare(mut value: &Expression) -> &Expression {
    while let Expression::At(_, inner) = value {
        value = inner;
    }

    value
}

/// Leaves out each local that is given something else than what another local leads to.
fn settle(found: &mut HashSet<Local>, given: &[(Local, &Expression)]) {
    loop {
        let others: Vec<Local> = given
            .iter()
            .filter(|(local, value)| found.contains(local) && !is_led_to(value, &|_| true))
            .map(|(local, _)| *local)
            .collect();
        if others.is_empty() {
            return;
        }
        for local in others {
            found.remove(&local);
        }
    }
}

/// Whether the value is one that a chain of reads leads to, as `Writer::is_at_hand` reads one.
fn is_led_to(value: &Expression, leads: &dyn Fn(Local) -> bool) -> bool {
    match value {
        Expression::Local(local) => leads(*local),
        Expression::Null(_) | Expression::Statics(_) => true,
        Expression::Field(value, ..) | Expression::Part(value, _) | Expression::At(_, value) => is_led_to(value, leads),
        Expression::Index(list, index, _) => is_led_to(list, leads) && is_quiet(index, leads),
        Expression::Conditional(condition, one, other) => {
            is_quiet(condition, leads) && is_led_to(one, leads) && is_led_to(other, leads)
        }
        _ => false,
    }
}

/// Whether working the expression out does nothing, as `Writer::is_quiet` says.
fn is_quiet(value: &Expression, leads: &dyn Fn(Local) -> bool) -> bool {
    match value {
        Expression::Int(_) | Expression::Float(_) | Expression::Bool(_) => true,
        Expression::At(_, value) | Expression::Unary(_, value) | Expression::IsNull(value) => is_quiet(value, leads),
        Expression::Binary(_, _, one, other) | Expression::And(one, other) | Expression::Or(one, other) => {
            is_quiet(one, leads) && is_quiet(other, leads)
        }
        Expression::Within(index, start, count) => [index, start, count].iter().all(|part| is_quiet(part, leads)),
        Expression::Count(value) | Expression::TextLength(value) => is_led_to(value, leads),
        // A number that a local holds is read whatever holds it.
        value => is_led_to(value, &|_| true),
    }
}

/// The locals that are read after something may have taken away what they hold.
fn taken_away(function: &Function, kills: &Kills) -> HashSet<Local> {
    let mut taken = HashSet::default();
    let mut any = false;
    each_in(&function.body, &mut |node| any |= kills.node(node));
    if !any {
        return taken;
    }
    let after = reads_after(function);
    let mut nulls = Nulls::default();
    nulls.block(&function.body, &mut HashSet::default());
    each_in(&function.body, &mut |node| {
        let Node::Statement(statement) = node else {
            return;
        };
        let place = std::ptr::from_ref(statement);
        let last = match statement {
            Statement::If { condition, .. } | Statement::Loop { condition, .. } if !kills.within(condition) => return,
            Statement::Try { .. } => return,
            Statement::If { .. } | Statement::Loop { .. } => false,
            Statement::Append(Place::Field(object, ..), value) => !kills.within(object) && !kills.within(value),
            Statement::Evaluate(expression) => is_last(expression, kills),
            _ => false,
        };
        let mut here = false;
        let mut named: Vec<Local> = Vec::new();
        each_in(std::slice::from_ref(statement), &mut |node| {
            here |= kills.node(node);
            if let Node::Expression(Expression::Local(local)) = node {
                named.push(*local);
            }
        });
        if !here {
            return;
        }
        let none = nulls.at.get(&place);
        let later = after.get(&place).into_iter().flatten().copied();
        taken.extend(later.filter(|local| !none.is_some_and(|none| none.contains(local))));
        if !last {
            taken.extend(named);
        }
    });

    taken
}

/// Whether a write is the last thing the expression does, once it has read all it reads.
fn is_last(expression: &Expression, kills: &Kills) -> bool {
    let quiet = |place: &Place| matches!(place, Place::Field(object, ..) if !kills.within(object));
    match expression {
        Expression::At(_, value) => is_last(value, kills),
        Expression::SetField(object, _, _, value) => !kills.within(object) && !kills.within(value),
        Expression::Mutate(_, place, values, _) => quiet(place) && !values.iter().any(|value| kills.within(value)),
        Expression::Put(place, key, value, _) => {
            quiet(place) && !kills.within(key) && !value.as_ref().is_some_and(|value| kills.within(value))
        }
        Expression::Remove(place, key, _) => quiet(place) && !kills.within(key),
        Expression::SetElement(place, index, value) => quiet(place) && !kills.within(index) && !kills.within(value),
        _ => false,
    }
}

/// The locals that are null while each statement runs, as an `if` around it found out.
#[derive(Default)]
struct Nulls {
    at: HashMap<*const Statement, HashSet<Local>>,
}

impl Nulls {
    fn block(&mut self, statements: &[Statement], nulls: &mut HashSet<Local>) {
        for statement in statements {
            self.at.insert(std::ptr::from_ref(statement), nulls.clone());
            match statement {
                Statement::If { condition, then, otherwise } => {
                    for (body, holds) in [(then, true), (otherwise, false)] {
                        let mut inner = nulls.clone();
                        nulls_where(condition, holds, &mut inner);
                        self.block(body, &mut inner);
                    }
                }
                Statement::Loop { body, step, .. } => {
                    let mut inner = nulls.clone();
                    each_in(std::slice::from_ref(statement), &mut |node| {
                        changed_by(node, &mut |local| _ = inner.remove(&local));
                    });
                    self.block(body, &mut inner.clone());
                    self.block(step, &mut inner);
                }
                _ => {}
            }
            each_in(std::slice::from_ref(statement), &mut |node| {
                changed_by(node, &mut |local| _ = nulls.remove(&local));
            });
        }
    }
}

/// Adds each local that is null where the condition holds, or where it does not.
fn nulls_where(condition: &Expression, holds: bool, nulls: &mut HashSet<Local>) {
    match condition {
        Expression::At(_, value) => nulls_where(value, holds, nulls),
        Expression::Unary(Unary::Not, value) => nulls_where(value, !holds, nulls),
        Expression::And(one, other) if holds => {
            nulls_where(one, true, nulls);
            nulls_where(other, true, nulls);
        }
        Expression::Or(one, other) if !holds => {
            nulls_where(one, false, nulls);
            nulls_where(other, false, nulls);
        }
        Expression::IsNull(value) if holds => {
            if let Expression::Local(local) = &**value {
                nulls.insert(*local);
            }
        }
        Expression::Binary(operator @ (Binary::Equal | Binary::NotEqual), _, one, other)
            if (*operator == Binary::Equal) == holds =>
        {
            match (&**one, &**other) {
                (Expression::Local(local), Expression::Null(_)) | (Expression::Null(_), Expression::Local(local)) => {
                    nulls.insert(*local);
                }
                _ => {}
            }
        }
        _ => {}
    }
}
