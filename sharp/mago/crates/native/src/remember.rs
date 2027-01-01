//! Keeps what a component of a page works out in a member with no parameters, as `found => this.orders.filter(…)`, until
//! something it read changes. Every event draws the page again, so a draw then costs what the event changed.
//!
//! A member is kept where it has a loop, and nothing it runs writes what others read or asks the world outside. What it
//! reads is a field of a class, or the entries of a collection. Each write of such a field in the whole program then
//! says so, and each change of a collection that more than the function making it can see.

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use crate::mir::Binary;
use crate::mir::ClassId;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::mir::Unary;
use crate::mir::walk;
use crate::mir::walk::Node;

/// What ends the name of the function that draws a component.
const DRAW: &[u8] = b"::pageDraw";

/// How many things sharp/runtime tells a change of apart, `SLOTS` there.
const SLOTS: usize = 64;

/// What sharp/runtime's functions whose names start so do: they read what they are given, and give a new value.
const READERS: [&str; 21] = [
    "sharp_abs_",
    "sharp_ceil",
    "sharp_compare",
    "sharp_explode",
    "sharp_float_to_text",
    "sharp_floor",
    "sharp_hash_text",
    "sharp_html_",
    "sharp_implode",
    "sharp_list_chunk_",
    "sharp_list_has_",
    "sharp_list_index_of_",
    "sharp_list_reversed_",
    "sharp_list_slice_",
    "sharp_list_sorted_",
    "sharp_max",
    "sharp_mb_",
    "sharp_min",
    "sharp_round",
    "sharp_str",
    "sharp_trim_",
];

/// Something a member reads that a write can change: a field, by the class that declares it and its index, or the entries
/// of a collection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Read {
    Entries,
    Field(usize, usize),
}

/// What becomes of a value where it is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Use {
    Read,
    Argument(FunctionId, usize),
    Set(Local),
    Returned,
    Kept,
}

/// Where a collection that changes is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Changed {
    Local(Local),
    Field(usize, usize),
}

/// What one function does by itself.
#[derive(Debug, Default)]
struct Does {
    /// Whether it does something no member that is kept may do.
    more: bool,
    loops: bool,
    reads: BTreeSet<Read>,
    calls: Vec<FunctionId>,
    /// The slots of the interface methods it calls.
    slots: Vec<usize>,
    makes: Vec<ClassId>,
    makers: Vec<FunctionId>,
    locals: Vec<(Local, Use)>,
    results: Vec<(FunctionId, Use)>,
    /// Each local it sets, and whether to a new collection that nothing else holds.
    sets: Vec<(Local, bool)>,
    changes: Vec<Changed>,
    /// Each field it writes, and whether it is one of the function's own object.
    writes: Vec<(usize, usize, bool)>,
}

/// The program as the pass asks about it.
struct Known {
    does: Vec<Does>,
    /// The constructors that only write the fields of the object they make.
    makers: BTreeSet<usize>,
}

/// A member that is kept, with what it reads.
struct Member {
    function: FunctionId,
    class: ClassId,
    reads: BTreeSet<Read>,
}

pub fn remember(program: &mut Program) {
    let roots = roots(program);
    let mut bodies: Vec<Vec<Statement>> =
        program.functions.iter_mut().map(|held| std::mem::take(&mut held.body)).collect();
    let does = bodies.iter_mut().zip(&program.functions).map(|(body, function)| {
        let mut does = Does::default();
        Reading { program, roots: &roots, function, does: &mut does }.block(body);

        does
    });
    let does: Vec<Does> = does.collect();
    let makers = does.iter().flat_map(|does| &does.makers).map(|maker| maker.0).collect::<BTreeSet<_>>();
    let makers = makers.into_iter().filter(|maker| only_writes_its_own(&does[*maker])).collect();
    let known = Known { does, makers };

    let members = members(program, &roots, &known);
    let mut slots = BTreeMap::new();
    for read in members.iter().flat_map(|member| &member.reads) {
        let next = slots.len() % SLOTS;
        slots.entry(*read).or_insert(next);
    }
    if !members.is_empty() {
        for (at, body) in bodies.iter_mut().enumerate() {
            let fresh = (0..program.functions[at].locals.len()).map(|local| known.is_fresh(program, at, Local(local)));
            let fresh = fresh.collect();
            let made = known.makers.contains(&at);
            Telling { classes: &program.classes, roots: &roots, slots: &slots, fresh, made }
                .block(body, &mut program.functions[at].locals);
        }
    }
    for (function, body) in program.functions.iter_mut().zip(bodies) {
        function.body = body;
    }
    for member in members {
        keep(program, &member, &slots);
    }
}

/// The class that declares the fields a class starts with, for each class.
fn roots(program: &Program) -> Vec<usize> {
    let of_value: BTreeMap<&[u8], usize> =
        (program.classes.iter().enumerate()).filter_map(|(at, class)| Some((class.value.as_deref()?, at))).collect();
    let bases: BTreeMap<&[u8], &[u8]> =
        program.facts.iter().filter_map(|facts| Some((facts.value.as_slice(), facts.base.as_deref()?))).collect();

    (0..program.classes.len())
        .map(|at| {
            let mut root = at;
            while let Some(above) = (program.classes[root].value.as_deref())
                .and_then(|value| bases.get(value))
                .and_then(|base| of_value.get(base))
            {
                root = *above;
            }

            root
        })
        .collect()
}

/// The expression without the site it is written at.
fn bare(mut expression: &Expression) -> &Expression {
    while let Expression::At(_, held) = expression {
        expression = held;
    }

    expression
}

fn is_own(object: &Expression) -> bool {
    matches!(bare(object), Expression::Local(Local(0)))
}

fn is_lambda(program: &Program, class: ClassId) -> bool {
    program.classes[class.0].value.as_deref().is_some_and(|value| value.starts_with(b"Function<"))
}

/// Reads what a function does.
struct Reading<'program> {
    program: &'program Program,
    roots: &'program [usize],
    function: &'program Function,
    does: &'program mut Does,
}

impl Reading<'_> {
    fn block(&mut self, block: &mut Vec<Statement>) {
        for statement in block {
            self.statement(statement);
        }
    }

    fn node(&mut self, node: Node<'_>, how: Use) {
        match node {
            Node::Statement(statement) => self.statement(statement),
            Node::Block(block) => self.block(block),
            Node::Expression(expression) => self.expression(expression, how),
            Node::Place(place) => {
                self.change(place);
                walk::of_place(place, &mut |part| self.node(part, Use::Read));
            }
        }
    }

    fn change(&mut self, place: &Place) {
        match place {
            Place::Local(local) => self.does.changes.push(Changed::Local(*local)),
            Place::Field(_, class, field) => {
                self.does.changes.push(Changed::Field(self.roots[class.0], *field));
            }
            // The list of lists is a place too, which is read next.
            Place::Element(..) => {}
        }
    }

    fn statement(&mut self, statement: &mut Statement) {
        let how = match statement {
            Statement::Set(local, value) => {
                let new =
                    matches!(bare(value), Expression::List(..) | Expression::Table { .. } | Expression::ArrayOf(_));
                self.does.sets.push((*local, new));
                Use::Set(*local)
            }
            Statement::Evaluate(_) => Use::Read,
            Statement::Return(_) => Use::Returned,
            Statement::Loop { .. } => {
                self.does.loops = true;
                Use::Kept
            }
            Statement::Try { catches, .. } => {
                self.does.sets.extend(catches.iter().filter_map(|catch| Some((catch.local?, false))));
                Use::Kept
            }
            Statement::If { .. }
            | Statement::Line(_)
            | Statement::Instance
            | Statement::Break(_)
            | Statement::Continue(_)
            | Statement::Throw(_)
            | Statement::Message(..)
            | Statement::Clear(_)
            | Statement::Append(..) => Use::Kept,
            Statement::ForEach { key, value, .. } => {
                self.does.sets.extend(key.iter().chain([&*value]).map(|local| (*local, false)));
                self.does.more = true;
                Use::Kept
            }
            _ => {
                self.does.more = true;
                Use::Kept
            }
        };
        walk::of_statement(statement, &mut |part| self.node(part, how));
    }

    /// Reads an expression whose value is used so.
    fn expression(&mut self, expression: &mut Expression, how: Use) {
        match expression {
            Expression::At(_, value) => return self.expression(value, how),
            Expression::Local(local) => {
                self.does.locals.push((*local, how));
                return;
            }
            Expression::Call(function, values) => {
                let function = *function;
                self.does.results.push((function, how));
                if self.program.functions[function.0].returns.is_some_and(is_function) {
                    self.does.more = true;
                }
                // The statics of a class get their first values once, whoever asks first.
                if !self.program.functions[function.0].name.ends_with(b"::statics") {
                    self.does.calls.push(function);
                }
                for (at, value) in values.iter_mut().enumerate() {
                    self.expression(value, Use::Argument(function, at));
                }
                return;
            }
            _ => {}
        }
        self.does.more |= !self.is_allowed(expression);
        let first = self.first_use(expression);
        let mut at = 0;
        walk::of_expression(expression, &mut |part| {
            self.node(part, if at == 0 || first.1 { first.0 } else { Use::Kept });
            at += 1;
        });
    }

    /// What becomes of the expression's first part, and whether of each of the others too.
    fn first_use(&self, expression: &Expression) -> (Use, bool) {
        match expression {
            Expression::Count(_)
            | Expression::Size(_)
            | Expression::Keys(..)
            | Expression::Values(..)
            | Expression::IsNull(_)
            | Expression::Field(..)
            | Expression::SetField(..)
            | Expression::Index(..)
            | Expression::Find(..)
            | Expression::Lookup(..)
            | Expression::Has(..) => (Use::Read, false),
            Expression::ListJoin(..) => (Use::Read, true),
            Expression::Runtime(symbol, ..) if is_reader(symbol) => (Use::Read, true),
            _ => (Use::Kept, true),
        }
    }

    /// Whether a member that is kept may run the expression, whose own doing is noted.
    fn is_allowed(&mut self, expression: &Expression) -> bool {
        let does = &mut *self.does;
        match expression {
            Expression::Int(_)
            | Expression::Float(_)
            | Expression::Bool(_)
            | Expression::Text(_)
            | Expression::Join(_)
            | Expression::IntToText(_)
            | Expression::Then(..)
            | Expression::Unary(..)
            | Expression::Case(..)
            | Expression::Facts
            | Expression::ClassOf(_)
            | Expression::Binary(..)
            | Expression::And(..)
            | Expression::Or(..)
            | Expression::Conditional(..)
            | Expression::Around(..)
            | Expression::Throw(..)
            | Expression::Leave(..)
            | Expression::Exception(..)
            | Expression::ExceptionMessage(_)
            | Expression::Statics(_)
            | Expression::List(..)
            | Expression::Null(_)
            | Expression::Some(_)
            | Expression::Unwrap(_)
            | Expression::IsNull(_)
            | Expression::Boxed(..)
            | Expression::IsOf(..)
            | Expression::IsKind(..)
            | Expression::Table { .. }
            | Expression::IntToFloat(_)
            | Expression::FloatToInt(_)
            | Expression::TextLength(_)
            | Expression::Mutate(..)
            | Expression::SetElement(..)
            | Expression::Put(..)
            | Expression::Remove(..) => true,
            Expression::Unboxed(kind, _) => !is_function(*kind),
            Expression::Assign(local, _) | Expression::Replace(local, _) | Expression::Address(local) => {
                does.sets.push((*local, false));

                !matches!(expression, Expression::Address(_))
            }
            Expression::Parsed(_, _, one, two) => {
                does.sets.extend([(*one, false), (*two, false)]);

                false
            }
            Expression::Allocate(class) => {
                does.makes.push(*class);

                true
            }
            Expression::New(class, maker, _) => {
                does.makes.push(*class);
                does.makers.push(*maker);
                does.calls.push(*maker);

                true
            }
            Expression::Copy(class, _) => {
                does.makes.push(*class);

                true
            }
            Expression::Initialize(object, class, fields) => {
                if !matches!(bare(object), Expression::Allocate(_) | Expression::Copy(..)) {
                    let root = self.roots[class.0];
                    does.writes.extend(fields.iter().map(|(field, _)| (root, *field, false)));
                }

                true
            }
            Expression::Field(_, class, field) | Expression::IsWritten(_, class, field) => {
                does.reads.insert(Read::Field(self.roots[class.0], *field));

                // A function of a field is any the program has.
                is_lambda(self.program, *class) || !is_function(self.program.classes[class.0].fields[*field])
            }
            Expression::SetField(object, class, field, _) => {
                does.writes.push((self.roots[class.0], *field, is_own(object)));

                true
            }
            Expression::Invoke(slot, _, values) => match values.first().map(bare) {
                // The function was made by what calls this, which answers for it.
                Some(Expression::Local(local)) if is_function(self.function.locals[local.0]) => true,
                Some(Expression::Local(_) | Expression::Field(..)) => {
                    does.slots.push(*slot);

                    true
                }
                _ => false,
            },
            Expression::Index(_, _, kind) | Expression::Find(_, _, kind) | Expression::Lookup(_, _, _, kind) => {
                does.reads.insert(Read::Entries);

                !is_function(*kind)
            }
            Expression::ListJoin(..)
            | Expression::Has(..)
            | Expression::Size(_)
            | Expression::Keys(..)
            | Expression::Values(..)
            | Expression::Count(_) => {
                does.reads.insert(Read::Entries);

                true
            }
            Expression::Runtime(symbol, ..) => {
                does.reads.insert(Read::Entries);
                does.loops |= symbol.starts_with("sharp_list_sorted_");

                is_reader(symbol)
            }
            _ => false,
        }
    }
}

fn is_function(kind: Type) -> bool {
    matches!(kind, Type::Function(_))
}

fn is_reader(symbol: &str) -> bool {
    READERS.iter().any(|name| symbol.starts_with(name))
}

/// Whether the constructor does no more with the object it makes than to read and write its fields, so nothing else
/// sees the object before it is made.
fn only_writes_its_own(does: &Does) -> bool {
    does.locals.iter().all(|(local, how)| local.0 != 0 || *how == Use::Read)
}

impl Known {
    /// Whether only the function sees the collections the local holds while it changes them.
    fn is_fresh(&self, program: &Program, function: usize, local: Local) -> bool {
        let does = &self.does[function];
        let mut sets = does.sets.iter().filter(|(set, _)| *set == local).peekable();

        local.0 >= program.functions[function].parameters
            && sets.peek().is_some()
            && sets.all(|(_, new)| *new)
            && does.locals.iter().all(|(used, how)| *used != local || matches!(how, Use::Read | Use::Returned))
    }

    /// Whether something may hold or change the value after it was used so in the function.
    fn is_kept(&self, function: usize, how: Use, seen: &mut BTreeSet<(usize, usize)>) -> bool {
        match how {
            Use::Read => false,
            Use::Kept | Use::Returned => true,
            Use::Set(local) => self.keeps(function, local, seen),
            Use::Argument(called, at) => self.keeps(called.0, Local(at), seen),
        }
    }

    fn keeps(&self, function: usize, local: Local, seen: &mut BTreeSet<(usize, usize)>) -> bool {
        if !seen.insert((function, local.0)) {
            return false;
        }
        let does = &self.does[function];

        does.changes.contains(&Changed::Local(local))
            || does.locals.iter().any(|(used, how)| *used == local && self.is_kept(function, *how, seen))
    }

    /// What the function reads with all it runs, where it does no more than a member that is kept may.
    fn read_by(&self, program: &Program, function: FunctionId) -> Option<BTreeSet<Read>> {
        let mut reads = BTreeSet::new();
        let mut loops = false;
        let mut seen = BTreeSet::new();
        let mut next = vec![function.0];
        while let Some(at) = next.pop() {
            if !seen.insert(at) {
                continue;
            }
            let does = &self.does[at];
            let run = &program.functions[at];
            let own = self.makers.contains(&at);
            let writes_more = does.writes.iter().any(|(.., of_own)| !(own && *of_own));
            let changes_more = does.changes.iter().any(|changed| match changed {
                Changed::Local(local) => !self.is_fresh(program, at, *local),
                Changed::Field(..) => true,
            });
            if does.more || writes_more || changes_more || run.asynchronous || run.yields.is_some() {
                return None;
            }
            loops |= does.loops;
            reads.extend(&does.reads);
            next.extend(does.calls.iter().map(|called| called.0));
            for slot in &does.slots {
                let classes = (0..program.classes.len()).filter(|class| !is_lambda(program, ClassId(*class)));
                next.extend(classes.filter_map(|class| Some((*program.classes[class].methods.get(*slot)?)?.0)));
            }
            for class in &does.makes {
                if is_lambda(program, *class) {
                    next.extend(program.classes[class.0].methods.iter().flatten().map(|called| called.0));
                }
            }
        }

        loops.then_some(reads)
    }

    /// Whether some function changes an object of a class the members make, which would change what is kept.
    fn are_changed(&self, program: &Program, roots: &[usize], function: FunctionId) -> bool {
        let mut seen = BTreeSet::new();
        let mut next = vec![function.0];
        let mut made = BTreeSet::new();
        while let Some(at) = next.pop() {
            if seen.insert(at) {
                let does = &self.does[at];
                next.extend(does.calls.iter().map(|called| called.0));
                for class in &does.makes {
                    made.insert(roots[class.0]);
                    next.extend(program.classes[class.0].methods.iter().flatten().map(|called| called.0));
                }
            }
        }

        self.does.iter().enumerate().any(|(at, does)| {
            does.writes.iter().any(|(class, _, own)| made.contains(class) && !(*own && self.makers.contains(&at)))
        })
    }
}

/// Each member of a component that is kept.
fn members(program: &Program, roots: &[usize], known: &Known) -> Vec<Member> {
    let mut found = Vec::new();
    for (at, class) in program.classes.iter().enumerate() {
        let mut methods = class.methods.iter().flatten().map(|method| program.functions[method.0].name.as_slice());
        let Some(name) = methods.find_map(|name| name.strip_suffix(DRAW)) else {
            continue;
        };
        // Two components of one name are told apart by their namespaces alone, which the functions' names leave out.
        let draw = [name, DRAW].concat();
        let alone = program.functions.iter().filter(|function| function.name == draw).count() == 1;
        let extended = roots.iter().enumerate().any(|(other, root)| other != at && *root == at);
        if !alone || extended || roots[at] != at {
            continue;
        }
        for (number, function) in program.functions.iter().enumerate() {
            let member = function.name.strip_prefix(name).is_some_and(|rest| rest.starts_with(b"::"));
            let Some(kind) = function.returns else {
                continue;
            };
            if !member || function.parameters != 1 || function.locals[0] != Type::Object || is_function(kind) {
                continue;
            }
            let function = FunctionId(number);
            let Some(reads) = known.read_by(program, function) else {
                continue;
            };
            let mut results = known.does.iter().enumerate().flat_map(|(caller, does)| {
                does.results.iter().filter(|(called, _)| *called == function).map(move |(_, how)| (caller, *how))
            });
            let held = kind.may_hold_objects()
                && kind != Type::Object
                && results.any(|(caller, how)| known.is_kept(caller, how, &mut BTreeSet::new()));
            if !held && !known.are_changed(program, roots, function) {
                found.push(Member { function, class: ClassId(at), reads });
            }
        }
    }

    found
}

fn change(slot: usize) -> Statement {
    let slot = i64::try_from(slot).unwrap_or_default();

    Statement::Evaluate(Expression::Runtime("sharp_remember_change", Type::Int, vec![Expression::Int(slot)]))
}

/// Says each change of what a member that is kept reads.
struct Telling<'program> {
    classes: &'program [crate::mir::Class],
    roots: &'program [usize],
    slots: &'program BTreeMap<Read, usize>,
    /// The locals whose collections only the function sees.
    fresh: Vec<bool>,
    /// Whether the function only makes its object.
    made: bool,
}

impl Telling<'_> {
    fn block(&self, block: &mut Vec<Statement>, locals: &mut Vec<Type>) {
        for mut statement in std::mem::take(block) {
            walk::of_statement(&mut statement, &mut |part| self.node(part, locals));
            let changed = match &statement {
                Statement::Clear(place)
                | Statement::Append(place, _)
                | Statement::ArraySet(place, ..)
                | Statement::ArrayPush(place, _)
                | Statement::ArrayIncrement(place, _) => self.changed(place),
                _ => Vec::new(),
            };
            block.push(statement);
            block.extend(changed);
        }
    }

    fn node(&self, node: Node<'_>, locals: &mut Vec<Type>) {
        match node {
            Node::Statement(statement) => {
                walk::of_statement(statement, &mut |part| self.node(part, locals));
            }
            Node::Block(block) => self.block(block, locals),
            Node::Place(place) => walk::of_place(place, &mut |part| self.node(part, locals)),
            Node::Expression(expression) => {
                walk::of_expression(expression, &mut |part| self.node(part, locals));
                self.expression(expression, locals);
            }
        }
    }

    /// What says that the collection at the place changed.
    fn changed(&self, place: &Place) -> Vec<Statement> {
        let mut root = place;
        while let Place::Element(list, _) = root {
            root = list;
        }
        let field = match root {
            Place::Local(local) if self.fresh.get(local.0).is_some_and(|fresh| *fresh) => return Vec::new(),
            Place::Field(_, class, field) => self.slots.get(&Read::Field(self.roots[class.0], *field)),
            _ => None,
        };

        self.slots.get(&Read::Entries).into_iter().chain(field).map(|slot| change(*slot)).collect()
    }

    fn expression(&self, expression: &mut Expression, locals: &mut Vec<Type>) {
        let after = match expression {
            Expression::Mutate(_, place, ..)
            | Expression::SetElement(place, ..)
            | Expression::Put(place, ..)
            | Expression::Remove(place, ..) => self.changed(place),
            Expression::Initialize(object, class, fields)
                if !matches!(bare(object), Expression::Allocate(_) | Expression::Copy(..)) =>
            {
                let read = |field: &usize| self.slots.get(&Read::Field(self.roots[class.0], *field));

                fields.iter().filter_map(|(field, _)| read(field)).map(|slot| change(*slot)).collect()
            }
            Expression::SetField(object, class, field, value) if !(self.made && is_own(object)) => {
                let Some(slot) = self.slots.get(&Read::Field(self.roots[class.0], *field)) else {
                    return;
                };
                let held = &self.classes[class.0];
                let kind = held.fields[*field];
                let plain = held.late.iter().all(|late| late.field != *field && late.flag != Some(*field));
                if plain && !held.shared && kind != Type::Mixed {
                    let (object, value) = (take(object), take(value));
                    *expression = written(object, *class, *field, value, kind, *slot, locals);

                    return;
                }

                vec![change(*slot)]
            }
            _ => return,
        };
        if !after.is_empty() {
            let value = Box::new(take(expression));
            *expression = Expression::Around(Vec::new(), value, after);
        }
    }
}

fn take(expression: &mut Expression) -> Expression {
    std::mem::replace(expression, Expression::Bool(false))
}

/// The write of a field, which says so where the field held another value.
fn written(
    object: Expression,
    class: ClassId,
    field: usize,
    value: Expression,
    kind: Type,
    slot: usize,
    locals: &mut Vec<Type>,
) -> Expression {
    let (of, new) = (Local(locals.len()), Local(locals.len() + 1));
    locals.extend([Type::Object, kind]);
    let object_of = || Box::new(Expression::Local(of));
    let held = Box::new(Expression::Field(object_of(), class, field));
    let given = Box::new(Expression::Local(new));
    let condition = if kind.is_counted() && kind != Type::Text {
        let same = Expression::Runtime("sharp_remember_same", Type::Bool, vec![*held, *given]);
        Expression::Unary(Unary::Not, Box::new(same))
    } else {
        Expression::Binary(Binary::NotEqual, kind, held, given)
    };
    let write = Expression::SetField(object_of(), class, field, Box::new(Expression::Local(new)));
    let mut after = vec![Statement::Set(of, Expression::Null(Type::Object))];
    if kind.is_counted() {
        after.push(Statement::Set(new, Expression::Null(kind)));
    }

    Expression::Around(
        vec![
            Statement::Set(of, object),
            Statement::Set(new, value),
            Statement::If { condition, then: vec![Statement::Evaluate(write), change(slot)], otherwise: Vec::new() },
        ],
        Box::new(Expression::Local(new)),
        after,
    )
}

/// Gives the component a field for what the member gave and one for when, and has the member give that while nothing it
/// reads changed since.
fn keep(program: &mut Program, member: &Member, slots: &BTreeMap<Read, usize>) {
    let Member { function, class, .. } = *member;
    let Some(kind) = program.functions[function.0].returns else {
        return;
    };
    let held = &mut program.classes[class.0];
    let (when, value) = (held.fields.len(), held.fields.len() + 1);
    held.fields.extend([Type::Int, kind]);
    held.cyclic |= kind.may_hold_objects();

    let worked_out = FunctionId(program.functions.len());
    let mut whole = program.functions[function.0].clone();
    whole.name.extend_from_slice(b"$worked_out");
    program.functions.push(whole);

    let own = || Box::new(Expression::Local(Local(0)));
    let field = |at| Expression::Field(own(), class, at);
    let set = |at, value| Statement::Evaluate(Expression::SetField(own(), class, at, Box::new(value)));
    let read = member.reads.iter().fold(0i64, |read, held| read | (1 << slots[held]));
    let stands = Expression::Runtime("sharp_remember_stands", Type::Bool, vec![field(when), Expression::Int(read)]);
    let member = &mut program.functions[function.0];
    member.locals.truncate(1);
    member.body = vec![
        Statement::If {
            condition: Expression::Unary(Unary::Not, Box::new(stands)),
            then: vec![
                set(value, Expression::Call(worked_out, vec![*own()])),
                set(when, Expression::Runtime("sharp_remember_now", Type::Int, Vec::new())),
            ],
            otherwise: Vec::new(),
        },
        Statement::Return(Some(field(value))),
    ];
}
