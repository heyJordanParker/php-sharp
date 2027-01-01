//! What a function only reads, and so counts nowhere, as Swift counts no argument.
//!
//! A caller holds what it passes until the call returns, so no function counts a parameter or `this` it assigns nothing
//! to. What is read from such a value stays held too while nothing changes it: a field that neither the function nor
//! anything it calls writes, and an element of a `List` held that way. A `List` changes only through the one place that
//! holds it, as every other holder has it copied first.
//!
//! A local that is set once and never changed holds its value until the function ends, or until the loop it stands in
//! comes to it again. So it lends its value too, to each local that is read in that loop alone. Every other local lends
//! its value for the statement that reads it, where that statement does not change it. Every other value is counted, as
//! is a lent one once it is kept.
//!
//! A `__destruct` can write any field as any object is released, so a program that has one lends a function's
//! parameters alone, but in a copy that `parallel()` runs: the build refuses a run's write to what was made before it.

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use mago_hash::HashSet;

use super::constant::is_constant;
use super::constant::is_empty_list;
use super::direct::Direct;
use super::stacked::stacked;
use super::steady::Kills;
use super::steady::steady;
use crate::mir::Binary;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk::Node;
use crate::walk::each;
use crate::walk::each_in;

/// The class and the index of each field that is written while a function runs, after its object is made.
pub(super) type Written = BTreeSet<(usize, usize)>;

/// What one function lends.
pub(super) struct Lender<'program> {
    /// Whether each local only ever holds what another holder keeps.
    locals: Vec<bool>,
    uses: Vec<Use>,
    written: &'program Written,
    /// Whether what is read from a lent value is lent.
    reads: bool,
    constructs: bool,
    /// Each list literal that stands on the function's stack, which nothing has to let go of.
    stacked: HashSet<*const Expression>,
    /// Each list literal that is made anew, as [`super::alone`] says.
    new: HashSet<*const Expression>,
    /// The locals that [`super::steady`] found. What is read from one is lent for a statement alone.
    steady: HashSet<Local>,
}

/// The loops a place in a function is in, the outermost first.
type Loops = Vec<usize>;

/// How a function uses one of its locals.
#[derive(Debug, Clone, Default)]
struct Use {
    /// The loops every use is in, or none for a local nothing uses.
    within: Option<Loops>,
    /// How many statements set it.
    sets: usize,
    /// Whether anything else changes it.
    changes: bool,
    /// Whether it changes while a statement still works out its values.
    nested: bool,
}

impl<'program> Lender<'program> {
    /// `reads` says whether what a lent value holds is lent, too.
    pub(super) fn new(
        function: &Function,
        constructs: bool,
        reads: bool,
        written: &'program Written,
        taken: &[bool],
        kills: &Kills,
        new: HashSet<*const Expression>,
    ) -> Self {
        // A paused body outlives the call that gave its values, so it holds each of them.
        let lends = !function.asynchronous && function.yields.is_none();
        let lent = |local: usize| if local < function.parameters { !taken[local] } else { reads };
        let locals = (0..function.locals.len()).map(|local| lends && lent(local)).collect();
        let uses = if lends && reads { uses(function) } else { vec![Use::default(); function.locals.len()] };
        let stacked = if lends && reads { stacked(function) } else { HashSet::default() };
        let mut lender =
            Self { locals, uses, written, reads: lends && reads, constructs, stacked, new, steady: HashSet::default() };
        if !lends {
            return lender;
        }
        let first = lender.locals.clone();
        lender.settle(function);
        if reads {
            let lent: Vec<bool> = taken.iter().map(|taken| !taken).collect();
            let mut steady = steady(function, &lent, kills);
            // What is read from a lent local is lent for longer than what is read from a steady one.
            steady.retain(|local| !lender.locals[local.0]);
            if !steady.is_empty() {
                lender.locals = first;
                lender.steady = steady;
                lender.settle(function);
            }
        }

        lender
    }

    /// Finds the locals that are lent: none that some statement gives a value it holds itself, nor one that takes its
    /// value from there.
    fn settle(&mut self, function: &Function) {
        loop {
            let mut owned = Vec::new();
            each_in(&function.body, &mut |node| self.owns(node, function.parameters, &mut owned));
            owned.retain(|local| !self.steady.contains(local));
            if !owned.iter().any(|local: &Local| std::mem::replace(&mut self.locals[local.0], false)) {
                return;
            }
        }
    }

    pub(super) fn local(&self, local: Local) -> bool {
        self.locals[local.0]
    }

    /// Whether the local holds what [`super::steady`] says it can hold with no count.
    pub(super) fn is_steady(&self, local: Local) -> bool {
        self.steady.contains(&local)
    }

    /// Whether the expression is a list literal that stands on the function's stack.
    pub(super) fn stacks(&self, expression: &Expression) -> bool {
        self.stacked.contains(&std::ptr::from_ref(expression))
    }

    /// Whether the expression is a collection that is made once.
    pub(super) fn is_constant(&self, expression: &Expression) -> bool {
        let is_new = self.new.contains(&std::ptr::from_ref(expression)) && !is_empty_list(expression);

        is_constant(expression) && !is_new && !self.stacks(expression)
    }

    /// Whether the value of the expression is one that another holder keeps until its statement is done.
    pub(super) fn lends(&self, expression: &Expression) -> bool {
        self.keeps(expression, &|local| self.local(local) || self.reads && !self.uses[local.0].nested)
    }

    /// Whether the value of the expression is one that another holder keeps for as long as the local `to` is read.
    fn lends_to(&self, expression: &Expression, to: Local) -> bool {
        self.keeps(expression, &|local| {
            let from = &self.uses[local.0];
            // A lent local holds what the loops around it can't take away, as each value it was given was checked so.
            let steady = !self.is_steady(local)
                && (self.local(local) || self.reads && from.sets <= 1 && !from.changes && !from.nested);

            steady && (!self.reads || self.within(local, to))
        })
    }

    /// Whether each use of `to` is in every loop that all uses of `from` are in.
    fn within(&self, from: Local, to: Local) -> bool {
        match (&self.uses[from.0].within, &self.uses[to.0].within) {
            (Some(from), Some(to)) => to.starts_with(from),
            _ => true,
        }
    }

    fn keeps(&self, expression: &Expression, local: &dyn Fn(Local) -> bool) -> bool {
        match expression {
            Expression::Local(read) => local(*read),
            // The local reads what it is given from its holder.
            Expression::Assign(written, _) => self.local(*written),
            Expression::Text(_)
            | Expression::Case(..)
            | Expression::Statics(_)
            | Expression::Null(_)
            | Expression::Throw(..) => true,
            Expression::List(..) | Expression::Table { .. } => self.stacks(expression) || self.is_constant(expression),
            // A constructor is still writing the fields of its object.
            Expression::Field(object, class, index) => {
                self.reads
                    && !self.constructs
                    && !self.written.contains(&(class.0, *index))
                    && self.keeps(object, local)
            }
            Expression::Index(list, ..) | Expression::Part(list, _) => self.reads && self.keeps(list, local),
            Expression::At(_, value)
            | Expression::Then(_, value)
            | Expression::Unboxed(Type::Object | Type::Text, value) => self.keeps(value, local),
            Expression::Conditional(_, then, otherwise) => self.keeps(then, local) && self.keeps(otherwise, local),
            _ => false,
        }
    }

    /// Adds each local that the node gives a value it holds itself.
    fn owns(&self, node: Node<'_>, parameters: usize, owned: &mut Vec<Local>) {
        // A parameter is its caller's only until it is given another value.
        let set = |local: &Local, value: &Expression| local.0 < parameters || !self.lends_to(value, *local);
        match node {
            Node::Expression(Expression::Assign(local, value)) if set(local, value) => owned.push(*local),
            Node::Statement(Statement::Set(local, value)) if set(local, value) => owned.push(*local),
            Node::Expression(Expression::Assign(..)) | Node::Statement(Statement::Set(..)) => {}
            _ => changed_by(node, &mut |local| owned.push(local)),
        }
    }
}

/// Calls `changed` with each local the node changes, itself or in the value it holds.
pub(crate) fn changed_by(node: Node<'_>, changed: &mut dyn FnMut(Local)) {
    match node {
        Node::Expression(Expression::Assign(local, _) | Expression::Replace(local, _) | Expression::Address(local))
        | Node::Statement(Statement::Set(local, _) | Statement::Start(local) | Statement::Resume(local)) => {
            changed(*local);
        }
        Node::Expression(Expression::Parsed(_, _, read, problems)) => {
            changed(*read);
            changed(*problems);
        }
        Node::Expression(
            Expression::Mutate(_, place, ..)
            | Expression::Put(place, ..)
            | Expression::Remove(place, ..)
            | Expression::Take(place, ..)
            | Expression::SetElement(place, ..),
        ) => local_of(place).into_iter().for_each(changed),
        Node::Statement(Statement::Global(globals)) => globals.iter().for_each(|(_, local)| changed(*local)),
        Node::Statement(Statement::ForEach { array, key, value, .. }) => {
            [Some(*array), *key, Some(*value)].into_iter().flatten().for_each(changed);
        }
        Node::Statement(Statement::Try { catches, .. }) => {
            catches.iter().filter_map(|caught| caught.local).for_each(changed);
        }
        Node::Statement(
            Statement::Clear(place, _)
            | Statement::Append(place, _)
            | Statement::ArraySet(place, ..)
            | Statement::ArrayPush(place, _)
            | Statement::ArrayIncrement(place, _),
        ) => local_of(place).into_iter().for_each(changed),
        _ => {}
    }
}

/// The locals whose list every turn of the loop writes an element of, and that no turn gives another holder.
pub(super) fn written_alone(condition: &Expression, body: &[Statement], step: &[Statement]) -> Vec<Local> {
    let mut written: Vec<Local> = Vec::new();
    for statement in body {
        let Statement::Evaluate(expression) = statement else {
            // A turn that ends early writes nothing after it.
            if matches!(statement, Statement::Set(..) | Statement::Append(..)) {
                continue;
            }
            break;
        };
        let mut inner = expression;
        while let Expression::At(_, within) = inner {
            inner = within;
        }
        if let Expression::SetElement(place, ..) = inner
            && let Some(local) = local_of(place)
            && !written.contains(&local)
        {
            written.push(local);
        }
    }
    let alone = stay_alone(&written, condition, body, step);

    written.into_iter().zip(alone).filter(|(_, alone)| *alone).map(|(local, _)| local).collect()
}

/// Whether no turn of the loop gives the list each local holds another holder, or the local another list.
pub(super) fn stay_alone(lists: &[Local], condition: &Expression, body: &[Statement], step: &[Statement]) -> Vec<bool> {
    if lists.is_empty() {
        return Vec::new();
    }
    // How often each is named, less how often what names it only reads the list.
    let mut kept = vec![0isize; lists.len()];
    let mut look = |node: Node<'_>| {
        let at = |local: &Local| lists.iter().position(|found| found == local);
        match node {
            Node::Expression(Expression::Local(local)) => {
                if let Some(at) = at(local) {
                    kept[at] += 1;
                }
            }
            Node::Expression(Expression::Index(list, ..) | Expression::Find(list, ..) | Expression::Count(list)) => {
                if let Expression::Local(local) = &**list
                    && let Some(at) = at(local)
                {
                    kept[at] -= 1;
                }
            }
            Node::Expression(Expression::SetElement(..)) | Node::Statement(Statement::Append(..)) => {}
            _ => changed_by(node, &mut |local| {
                if let Some(at) = at(&local) {
                    kept[at] += 1;
                }
            }),
        }
    };
    each(condition, &mut look);
    each_in(body, &mut look);
    each_in(step, &mut look);

    kept.into_iter().map(|kept| kept == 0).collect()
}

/// How many elements a loop adds to a list, where code before it can tell.
pub(super) struct Growth<'body> {
    /// Each list, with how many elements a turn adds to it, and whether it adds no others: an `if` or a loop in the turn
    /// may fill the room that stands for the turns to come.
    pub(super) lists: Vec<(Local, u64, bool)>,
    /// The local that counts the turns, and what it stays below, or gets to where `through` is set.
    pub(super) index: Local,
    pub(super) end: &'body Expression,
    pub(super) through: bool,
}

/// What a loop that counts up by one adds to each list on every turn.
pub(super) fn growth<'body>(
    condition: &'body Expression,
    body: &[Statement],
    step: &[Statement],
) -> Option<Growth<'body>> {
    fn bare(mut expression: &Expression) -> &Expression {
        while let Expression::At(_, inner) = expression {
            expression = inner;
        }

        expression
    }
    let mut lists: Vec<(Local, u64)> = Vec::new();
    for statement in body {
        if let Statement::Append(Place::Local(list), _) = statement {
            match lists.iter_mut().find(|(found, _)| found == list) {
                Some((_, times)) => *times += 1,
                None => lists.push((*list, 1)),
            }
        }
    }
    let Expression::Binary(operator @ (Binary::Less | Binary::LessOrEqual), Type::Int, index, end) = bare(condition)
    else {
        return None;
    };
    let &Expression::Local(index) = bare(index) else {
        return None;
    };
    let mut steady = Vec::new();
    each(end, &mut |node| {
        if let Node::Expression(Expression::Local(local)) = node {
            steady.push(*local);
        }
    });
    let (stepped, next) = match step {
        [Statement::Set(stepped, next)] => (stepped, next),
        [Statement::Evaluate(value)] => match bare(value) {
            Expression::Assign(stepped, next) | Expression::Replace(stepped, next) => (stepped, &**next),
            _ => return None,
        },
        _ => return None,
    };
    let counts = matches!(bare(next), Expression::Binary(Binary::Add, Type::Int, from, by)
        if matches!(bare(from), Expression::Local(from) if from == stepped) && matches!(bare(by), Expression::Int(1)));
    if lists.is_empty() || *stepped != index || !counts {
        return None;
    }
    let (mut whole, mut changed) = (true, Vec::new());
    each_in(body, &mut |node| {
        whole &= !matches!(
            node,
            Node::Statement(Statement::Break(_) | Statement::Continue(_) | Statement::Return(_) | Statement::Goto(_))
                | Node::Expression(Expression::Leave(..))
        );
        changed_by(node, &mut |local| changed.push((local, matches!(node, Node::Statement(Statement::Append(..))))));
    });
    let kept = |local: Local| !changed.iter().any(|(found, _)| *found == local);
    lists.retain(|(list, _)| changed.iter().all(|(found, appends)| found != list || *appends));
    if !whole || !kept(index) || !steady.into_iter().all(kept) || lists.is_empty() {
        return None;
    }

    let appends = |list: Local| changed.iter().filter(|(found, _)| *found == list).count() as u64;
    let lists = lists.into_iter().map(|(list, times)| (list, times, appends(list) == times)).collect();

    Some(Growth { lists, index, end, through: *operator == Binary::LessOrEqual })
}

/// How the function uses each of its locals.
fn uses(function: &Function) -> Vec<Use> {
    let mut uses = vec![Use::default(); function.locals.len()];
    let mut loops = Loops::new();
    let mut entered = 0;
    // The expression that is a statement of its own, which has worked out its values once it changes a local.
    let mut alone: Option<*const Expression> = None;
    for found in &mut uses[..function.parameters] {
        found.within = Some(Loops::new());
    }
    each_in(&function.body, &mut |node| {
        match node {
            Node::Entered => {
                loops.push(entered);
                entered += 1;
            }
            Node::Left => {
                loops.pop();
            }
            Node::Statement(Statement::Evaluate(expression)) => {
                let mut inner = expression;
                while let Expression::At(_, within) = inner {
                    inner = within;
                }
                alone = Some(std::ptr::from_ref(inner));
            }
            _ => {}
        }
        let mut read = |local: Local| {
            let found = &mut uses[local.0];
            let shared = found.within.as_ref().map_or(loops.len(), |within| {
                within.iter().zip(&loops).take_while(|(one, other)| one == other).count()
            });
            found.within = Some(loops[..shared].to_vec());
        };
        match node {
            Node::Expression(Expression::Local(local) | Expression::Valid(local) | Expression::Current(local, _)) => {
                read(*local);
            }
            _ => changed_by(node, &mut read),
        }
        let nested = matches!(node, Node::Expression(expression) if alone != Some(std::ptr::from_ref(expression)));
        let set = matches!(node, Node::Statement(Statement::Set(..)));
        changed_by(node, &mut |local| {
            let found = &mut uses[local.0];
            found.sets += usize::from(set);
            found.changes |= !set;
            found.nested |= nested;
        });
    });

    uses
}

/// The starts of the names of the runtime's functions that work on numbers, texts and lists of them alone.
const PLAIN: [&str; 28] = [
    "sharp_abs_",
    "sharp_ceil",
    "sharp_characters",
    "sharp_chr",
    "sharp_code_points",
    "sharp_cos",
    "sharp_exp",
    "sharp_float_",
    "sharp_floor",
    "sharp_greater_",
    "sharp_implode",
    "sharp_int_",
    "sharp_is_numeric",
    "sharp_lesser_",
    "sharp_list_",
    "sharp_log",
    "sharp_mb_",
    "sharp_number_",
    "sharp_ord",
    "sharp_pow",
    "sharp_round",
    "sharp_sin",
    "sharp_sqrt",
    "sharp_str_",
    "sharp_strspn",
    "sharp_substr",
    "sharp_tan",
    "sharp_text_",
];

/// Whether the runtime's function works on [`PLAIN`] values, and so runs none of the program's code.
pub(super) fn is_plain(symbol: &str) -> bool {
    PLAIN.iter().any(|start| symbol.starts_with(start))
}

/// The local a change of the place changes, or none for a place in a field.
fn local_of(place: &Place) -> Option<Local> {
    match place {
        Place::Local(local) => Some(*local),
        Place::Field(..) => None,
        Place::Element(outer, _) => local_of(outer),
    }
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
            if let Node::Expression(Expression::New(_, constructor, _) | Expression::Value(_, constructor, _)) = node {
                found.insert(constructor.0);
            }
        });
    }

    found
}

/// What each function can write while it runs, itself or through what it calls, with the same field of each class above
/// and below the one the code names.
pub(super) fn written(program: &Program, constructors: &BTreeSet<usize>, direct: &Direct) -> Vec<Written> {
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
                Node::Expression(
                    Expression::Call(function, _)
                    | Expression::Parallel(function, ..)
                    | Expression::Sorted(function, ..),
                ) => {
                    called.insert(function.0);
                    None
                }
                Node::Expression(Expression::New(_, constructor, _) | Expression::Value(_, constructor, _)) => {
                    called.insert(constructor.0);
                    None
                }
                Node::Expression(Expression::Invoke(slot, _, values)) => {
                    match direct.called(&program.classes, id, *slot, values.first()) {
                        Some(only) => called.insert(only.0),
                        None => *slot < width && called.insert(functions + slot),
                    };
                    None
                }
                // The runtime runs the program's code by name, and a paused body runs beside this one.
                Node::Expression(Expression::Runtime(symbol, ..) | Expression::Given(symbol, ..))
                    if is_plain(symbol) =>
                {
                    None
                }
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
                Node::Expression(Expression::Initialize(_, class, values)) => {
                    writes.extend(values.iter().map(|(index, _)| (class.0, *index)));
                    None
                }
                Node::Expression(
                    Expression::Mutate(_, place, ..)
                    | Expression::Put(place, ..)
                    | Expression::Remove(place, ..)
                    | Expression::Take(place, ..)
                    | Expression::SetElement(place, ..),
                ) => Some(place.as_ref()),
                Node::Statement(
                    Statement::Clear(place, _)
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
                    Place::Field(object, class, index) => {
                        if !own(object) {
                            writes.insert((class.0, *index));
                        }
                        None
                    }
                    Place::Local(_) => None,
                };
            }
        });
    }
    let related = |one: usize, other: usize| {
        let (one, other) = (&program.classes[one], &program.classes[other]);
        one.name == other.name || other.is_above(one) || one.is_above(other)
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
    found.truncate(functions);

    found
}
