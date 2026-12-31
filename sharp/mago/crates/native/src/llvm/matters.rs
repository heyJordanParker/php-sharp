//! Which values can lead to one whose end does something, such as an open file or a paused body with a `finally`.
//!
//! The end of every other value shows nowhere, so it can come as soon as nothing reads the value. Each local, field,
//! class and function is a node, and an edge says that what the one holds can come to the other: by a write, a call, a
//! `return` or a `throw`. What a node with such a value reaches can lead to that value.

use mago_hash::HashMap;
use mago_hash::HashSet;

use super::borrow::is_plain;
use super::has_finally;
use crate::mir::ClassId;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk::Node;
use crate::walk::each_in;

/// The runtime's functions that give a value whose end does nothing, by how their names start.
const PLAIN: [&str; 7] = [
    "sharp_parse_",
    "sharp_json_",
    "sharp_typed_",
    "sharp_library_row",
    "sharp_look_step",
    "sharp_property_write",
    "sharp_database_column",
];

/// The node of a value whose end does something, and the one of what is thrown.
const MATTERS: usize = 0;
const THROWN: usize = 1;

/// What of a program can lead to such a value.
pub(super) struct Matters {
    places: Places,
    found: Vec<bool>,
}

/// Where the nodes of each function's locals, each class's fields and the rest start.
struct Places {
    locals: Vec<usize>,
    /// What each function gives, and what an `Async` of a call of it holds.
    gives: usize,
    paused: usize,
    classes: usize,
    fields: Vec<usize>,
    /// What a call of each slot gives.
    slots: usize,
    count: usize,
}

impl Places {
    fn of(program: &Program) -> Self {
        let mut count = THROWN + 1;
        let mut take = |some: usize| {
            count += some;

            count - some
        };
        let locals = program.functions.iter().map(|function| take(function.locals.len())).collect();
        let fields = program.classes.iter().map(|class| take(class.fields.len())).collect();
        let gives = take(program.functions.len());
        let paused = take(program.functions.len());
        let classes = take(program.classes.len());
        let slots = take(program.classes.iter().map(|class| class.methods.len()).max().unwrap_or_default());

        Self { locals, gives, paused, classes, fields, slots, count }
    }

    /// The nodes of numbers and texts, which lead to nothing.
    fn empty(&self, program: &Program) -> HashSet<usize> {
        let mut empty = HashSet::default();
        for (id, function) in program.functions.iter().enumerate() {
            let locals = function.locals.iter().enumerate().filter(|(_, kind)| !leads(**kind));
            empty.extend(locals.map(|(local, _)| self.local(id, Local(local))));
            if function.yields.or(function.returns).is_some_and(|kind| !leads(kind)) {
                empty.insert(self.gives + id);
            }
        }
        for (id, class) in program.classes.iter().enumerate() {
            let fields = class.fields.iter().enumerate().filter(|(_, kind)| !leads(**kind));
            empty.extend(fields.map(|(index, _)| self.field(ClassId(id), index)));
        }

        empty
    }

    fn local(&self, function: usize, local: Local) -> usize {
        self.locals[function] + local.0
    }

    fn field(&self, class: ClassId, index: usize) -> usize {
        self.fields[class.0] + index
    }

    fn class(&self, class: ClassId) -> usize {
        self.classes + class.0
    }

    fn root(&self, function: usize, place: &Place) -> usize {
        match place {
            Place::Local(local) => self.local(function, *local),
            Place::Field(_, class, index) => self.field(*class, *index),
            Place::Element(outer, _) => self.root(function, outer),
        }
    }

    /// The nodes whose value the expression can give, or a part of it.
    fn sources(&self, id: usize, value: &Expression, found: &mut Vec<usize>) {
        let mut each = |values: &mut dyn Iterator<Item = &Expression>| {
            for value in values {
                self.sources(id, value, found);
            }
        };
        match value {
            Expression::Int(_)
            | Expression::Float(_)
            | Expression::Bool(_)
            | Expression::Text(_)
            | Expression::Join(_)
            | Expression::IntToText(_)
            | Expression::Unary(..)
            | Expression::Binary(..)
            | Expression::And(..)
            | Expression::Or(..)
            | Expression::Null(_)
            | Expression::IsNull(_)
            | Expression::Count(_)
            | Expression::Throw(..)
            | Expression::Leave(..)
            | Expression::Exception(..)
            | Expression::ExceptionMessage(_)
            | Expression::ExceptionClass(_)
            | Expression::ClassOf(_)
            | Expression::InstanceOf(..)
            | Expression::IsKind(..)
            | Expression::IsOf(..)
            | Expression::ThrownIs(..)
            | Expression::IsWritten(..)
            | Expression::IsGone(..)
            | Expression::Has(..)
            | Expression::Size(_)
            | Expression::Places(_)
            | Expression::Parsed(..)
            | Expression::TextLength(_)
            | Expression::Valid(_)
            | Expression::IntToFloat(_)
            | Expression::Small(..)
            | Expression::Whole(..)
            | Expression::FloatToInt(_) => {}
            Expression::Local(local)
            | Expression::Assign(local, _)
            | Expression::Replace(local, _)
            | Expression::Current(local, _) => found.push(self.local(id, *local)),
            Expression::Then(_, value)
            | Expression::At(_, value)
            | Expression::Around(_, value, _)
            | Expression::Some(value)
            | Expression::Unwrap(value)
            | Expression::Part(value, _)
            | Expression::Boxed(_, value)
            | Expression::Collected(_, value)
            | Expression::Unboxed(_, value)
            | Expression::Await(value, _)
            | Expression::Taken(value, _)
            | Expression::Origin(value)
            | Expression::Caused(value, _)
            | Expression::Index(value, ..)
            | Expression::Find(value, ..)
            | Expression::Lookup(value, ..)
            | Expression::EntryKey(value, ..)
            | Expression::EntryValue(value, ..)
            | Expression::Keys(value, ..)
            | Expression::Values(value, ..)
            | Expression::Sorted(_, _, value, _)
            | Expression::SetElement(_, _, value) => self.sources(id, value, found),
            Expression::Conditional(_, one, other)
            | Expression::Kept(one, other)
            | Expression::ListJoin(_, one, other) => each(&mut [&**one, &**other].into_iter()),
            Expression::Field(_, class, index) | Expression::SetField(_, class, index, _) => {
                found.push(self.field(*class, *index));
            }
            Expression::New(class, ..)
            | Expression::Allocate(class)
            | Expression::Case(class, _)
            | Expression::Statics(class) => found.push(self.class(*class)),
            Expression::Copy(class, value) | Expression::Initialize(value, class, _) => {
                self.sources(id, value, found);
                found.push(self.class(*class));
            }
            Expression::Value(flat, ..) => found.push(self.class(ClassId(flat.class))),
            Expression::Fields(flat, value, _) => {
                if let Some(value) = value {
                    self.sources(id, value, found);
                }
                found.push(self.class(ClassId(flat.class)));
            }
            Expression::Call(called, _) | Expression::Parallel(called, ..) => {
                found.extend([self.gives + called.0, self.paused + called.0]);
            }
            Expression::Invoke(slot, ..) => found.push(self.slots + slot),
            Expression::List(_, values) => each(&mut values.iter()),
            Expression::Table { entries, .. } => {
                each(&mut entries.iter().flat_map(|(key, value)| std::iter::once(key).chain(value)));
            }
            Expression::Put(place, ..) | Expression::Take(place, ..) | Expression::Remove(place, ..) => {
                found.push(self.root(id, place));
            }
            Expression::Mutate(symbol, place, values, gives) => {
                each(&mut values.iter());
                found.push(self.root(id, place));
                if !is_plain(symbol) && gives.is_some_and(can_matter) {
                    found.push(MATTERS);
                }
            }
            Expression::Runtime(_, gives, _) | Expression::Given(_, gives, _) if !leads(*gives) => {}
            Expression::Runtime(symbol, gives, values) | Expression::Given(symbol, gives, values) => {
                each(&mut values.iter());
                let ends_plainly = is_plain(symbol) || PLAIN.iter().any(|start| symbol.starts_with(start));
                if !ends_plainly && can_matter(*gives) {
                    found.push(MATTERS);
                }
            }
            Expression::ExceptionPrevious(_) => found.push(THROWN),
            _ => found.push(MATTERS),
        }
    }
}

impl Matters {
    pub(super) fn of(program: &Program) -> Self {
        let places = Places::of(program);
        let mut flows = Flows { program, count: places.count, places, edges: Vec::new(), taken: HashMap::default() };
        // The number of an object says how many are held, and a `__destruct` runs at the end of any.
        let mut all = program.classes.iter().any(|class| class.destructs || class.numbered);
        for (id, function) in program.functions.iter().enumerate() {
            each_in(&function.body, &mut |node| {
                all |= matches!(node, Node::Expression(Expression::Named(..) | Expression::Called(..)));
                flows.node(id, node);
            });
        }
        flows.around();
        let mut found = vec![all; flows.count];
        let mut next = vec![Vec::new(); flows.count];
        for (from, to) in flows.edges {
            next[from].push(to);
        }
        let empty = flows.places.empty(program);
        let mut pending = vec![MATTERS];
        while let Some(at) = pending.pop() {
            found[at] = true;
            pending.extend(next[at].drain(..).filter(|to| !found[*to] && !empty.contains(to)));
        }

        Self { places: flows.places, found }
    }

    pub(super) fn local(&self, function: usize, local: Local) -> bool {
        self.found[self.places.local(function, local)]
    }

    pub(super) fn field(&self, class: ClassId, index: usize) -> bool {
        self.found[self.places.field(class, index)]
    }

    /// Whether the value of the expression in the function can.
    pub(super) fn value(&self, function: usize, value: &Expression) -> bool {
        let mut sources = Vec::new();
        self.places.sources(function, value, &mut sources);

        sources.into_iter().any(|source| self.found[source])
    }
}

struct Flows<'program> {
    program: &'program Program,
    places: Places,
    count: usize,
    edges: Vec<(usize, usize)>,
    /// The node of each argument of each slot.
    taken: HashMap<(usize, usize), usize>,
}

impl Flows<'_> {
    fn flow(&mut self, function: usize, value: &Expression, to: usize) {
        let mut from = Vec::new();
        self.places.sources(function, value, &mut from);
        self.edges.extend(from.into_iter().map(|from| (from, to)));
    }

    fn passed(&mut self, function: usize, called: FunctionId, values: &[Expression], first: usize) {
        for (at, value) in values.iter().enumerate() {
            if first + at < self.program.functions[called.0].locals.len() {
                self.flow(function, value, self.places.local(called.0, Local(first + at)));
            }
        }
    }

    fn argument(&mut self, slot: usize, at: usize) -> usize {
        *self.taken.entry((slot, at)).or_insert_with(|| {
            self.count += 1;

            self.count - 1
        })
    }

    /// What the classes and the calls of the runtime make flow, beside what the code says.
    fn around(&mut self) {
        let program = self.program;
        let by_name: HashMap<&[u8], usize> =
            program.classes.iter().enumerate().map(|(id, class)| (class.name.as_slice(), id)).collect();
        for (id, function) in program.functions.iter().enumerate() {
            if !function.asynchronous && function.yields.is_none() {
                continue;
            }
            let paused = self.places.paused + id;
            self.edges.push((self.places.gives + id, paused));
            self.edges.extend((0..function.locals.len()).map(|local| (self.places.local(id, Local(local)), paused)));
            if function.yields.is_some() && has_finally(&function.body) {
                self.edges.push((MATTERS, paused));
            }
        }
        for (id, class) in program.classes.iter().enumerate() {
            let own = self.places.class(ClassId(id));
            for index in 0..class.fields.len() {
                let field = self.places.field(ClassId(id), index);
                self.edges.push((field, own));
                for above in class.above.iter().filter_map(|above| by_name.get(above.as_slice())) {
                    if index < program.classes[*above].fields.len() {
                        let above = self.places.field(ClassId(*above), index);
                        self.edges.extend([(field, above), (above, field)]);
                    }
                }
            }
            for (slot, method) in class.methods.iter().enumerate() {
                let Some(method) = method else {
                    continue;
                };
                let function = &program.functions[method.0];
                if function.parameters > 0 {
                    self.edges.push((own, self.places.local(method.0, Local(0))));
                }
                for at in 1..function.parameters {
                    let taken = self.argument(slot, at);
                    self.edges.push((taken, self.places.local(method.0, Local(at))));
                }
                let given = self.places.slots + slot;
                self.edges.extend([(self.places.gives + method.0, given), (self.places.paused + method.0, given)]);
            }
        }
    }

    fn node(&mut self, id: usize, node: Node<'_>) {
        match node {
            Node::Statement(statement) => self.statement(id, statement),
            Node::Expression(expression) => self.expression(id, expression),
            Node::Entered | Node::Left => {}
        }
    }

    fn statement(&mut self, id: usize, statement: &Statement) {
        match statement {
            Statement::Set(local, value) => self.flow(id, value, self.places.local(id, *local)),
            Statement::Yield(value) | Statement::Return(Some(value)) => self.flow(id, value, self.places.gives + id),
            Statement::Throw(value) => self.flow(id, value, THROWN),
            Statement::Append(place, value) => self.flow(id, value, self.places.root(id, place)),
            Statement::Try { catches, .. } => {
                let caught = catches.iter().filter_map(|caught| caught.local);
                self.edges.extend(caught.map(|local| (THROWN, self.places.local(id, local))));
            }
            Statement::ForEach { key, value, .. } => {
                let written = key.iter().chain([value]);
                self.edges.extend(written.map(|local| (MATTERS, self.places.local(id, *local))));
            }
            Statement::ArraySet(place, ..) | Statement::ArrayPush(place, _) => {
                self.edges.push((MATTERS, self.places.root(id, place)));
            }
            Statement::Global(globals) => {
                self.edges.extend(globals.iter().map(|(_, local)| (MATTERS, self.places.local(id, *local))));
            }
            _ => {}
        }
    }

    fn expression(&mut self, id: usize, expression: &Expression) {
        match expression {
            Expression::Assign(local, value) | Expression::Replace(local, value) => {
                self.flow(id, value, self.places.local(id, *local));
            }
            Expression::Address(local) => self.edges.push((MATTERS, self.places.local(id, *local))),
            Expression::Parsed(_, value, read, _) => self.flow(id, value, self.places.local(id, *read)),
            Expression::SetField(_, class, index, value) => self.flow(id, value, self.places.field(*class, *index)),
            Expression::Initialize(_, class, values) => {
                for (index, value) in values {
                    self.flow(id, value, self.places.field(*class, *index));
                }
            }
            Expression::Fields(flat, _, values) => {
                for (index, value) in values {
                    self.flow(id, value, self.places.field(ClassId(flat.class), *index));
                }
            }
            Expression::Call(called, values) | Expression::Parallel(called, values, _) => {
                self.passed(id, *called, values, 0);
            }
            Expression::New(class, called, values) => self.made(id, *class, *called, values),
            Expression::Value(flat, called, values) => self.made(id, ClassId(flat.class), *called, values),
            Expression::Invoke(slot, _, values) => {
                for (at, value) in values.iter().enumerate().skip(1) {
                    let taken = self.argument(*slot, at);
                    self.flow(id, value, taken);
                }
            }
            Expression::Sorted(called, _, list, by) => {
                self.flow(id, by, self.places.local(called.0, Local(0)));
                for at in [1, 2] {
                    self.flow(id, list, self.places.local(called.0, Local(at)));
                }
            }
            Expression::SetElement(place, _, value) => self.flow(id, value, self.places.root(id, place)),
            Expression::Put(place, key, value, _) => {
                self.flow(id, key, self.places.root(id, place));
                if let Some(value) = value {
                    self.flow(id, value, self.places.root(id, place));
                }
            }
            Expression::Mutate(_, place, values, _) => {
                for value in values {
                    self.flow(id, value, self.places.root(id, place));
                }
            }
            Expression::Throw(value, _) => self.flow(id, value, THROWN),
            _ => {}
        }
    }

    fn made(&mut self, id: usize, class: ClassId, constructor: FunctionId, values: &[Expression]) {
        self.edges.push((self.places.class(class), self.places.local(constructor.0, Local(0))));
        self.passed(id, constructor, values, 1);
    }
}

/// Whether a value of the type that the runtime makes can be one whose end does something.
const fn can_matter(kind: Type) -> bool {
    matches!(kind, Type::Object | Type::Mixed | Type::Array | Type::Async | Type::Function(_))
}

/// Whether a value of the type can lead to an object.
pub(super) fn leads(kind: Type) -> bool {
    match kind {
        Type::Struct(flat) | Type::List(Element::Flat(flat)) => flat.leads(),
        Type::List(Element::Word | Element::Byte | Element::Maybe | Element::Small(_))
        | Type::Table { values: Element::Word | Element::Byte | Element::Maybe, .. } => false,
        kind => kind.may_hold_objects(),
    }
}
