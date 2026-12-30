//! Holds the objects of small classes as their fields, where nothing in the program tells an object from its fields.
//!
//! An object is a piece of memory, a count of its holders and an address, and a `List` of a million of them is a
//! million pieces. Most small structs need none of that: their fields never change, nothing asks whether two of them
//! are one object, and no code of the runtime takes them. The whole program is known here, so this finds those, and
//! holds each one in registers, in a slot of its own size, or in a `List` one after another.
//!
//! It works as points-to analyses by unification do (Steensgaard 1996). Each local, field, parameter and result that
//! holds an object or a `List` gets a [`Node`], and two places a value moves between share one. A node knows the classes
//! of the objects that reach it and whether something asks for an object there. Where one node stays an object, all
//! that share it do, so no value ever changes how it is held.
//!
//! A function of the library that works on every `List`, such as `map`, would tie all of them together. So each call
//! gets a copy of its own first, which is dropped again where it changed nothing.

use mago_hash::HashMap;

use crate::mir::Class;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Flat;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::JsonRead;
use crate::mir::Local;
use crate::mir::Part;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk::Child;
use crate::walk::children;

/// The most words a class's fields take. A larger one costs more to copy than to share.
const WORDS: usize = 8;

/// The most counted references among them, since each holder of the fields counts every one.
const COUNTED: u32 = 3;

/// The runtime's functions on a `List` of references that it has for one of fields too.
const LISTS: [(&str, &str); 12] = [
    ("sharp_list_reversed_references", "sharp_list_reversed_fields"),
    ("sharp_list_slice_references", "sharp_list_slice_fields"),
    ("sharp_list_chunk_references", "sharp_list_chunk_fields"),
    ("sharp_list_sorted_references_by_ints", "sharp_list_sorted_fields_by_ints"),
    ("sharp_list_sorted_references_by_floats", "sharp_list_sorted_fields_by_floats"),
    ("sharp_list_sorted_references_by_texts", "sharp_list_sorted_fields_by_texts"),
    ("sharp_list_sorted_references_by_nullables", "sharp_list_sorted_fields_by_nullables"),
    ("sharp_list_extend_references", "sharp_list_extend_fields"),
    ("sharp_list_clear_references", "sharp_list_clear_fields"),
    ("sharp_list_remove_at_references", REMOVE),
    ("sharp_list_insert_references", INSERT),
    ("sharp_list_set_references", REPLACE),
];

/// The changes of one element, which compiled code reads and writes itself.
pub(crate) const REMOVE: &str = "sharp_list_remove_at_fields";
pub(crate) const INSERT: &str = "sharp_list_insert_fields";
pub(crate) const REPLACE: &str = "sharp_list_set_fields";

/// How large a function is copied for a call of it, in expressions, how deep copies call copies, and how many there are.
const COPIED: usize = 160;
const DEEP: usize = 3;
const COPIES: usize = 4096;

type Node = usize;

/// What is known of the values that reach a node.
#[derive(Debug, Clone, Default)]
struct Known {
    /// The node of a `List`'s elements.
    element: Option<Node>,
    /// The classes of the objects.
    classes: Vec<usize>,
    /// Something needs an object, or a `List` of them, here.
    pinned: bool,
    /// Code that is not known takes the value, and what it holds, too.
    leaves: bool,
    /// The value comes from code that is not known.
    arrives: bool,
}

/// Holds what can be held as its fields so, in the whole program.
pub(crate) fn flatten(program: &mut Program) {
    if !is_known(program) || !program.classes.iter().any(may_be_flat) {
        return;
    }
    let safe = constructors(program);
    let originals = program.functions.len();
    let copied = copy_calls(program);
    let mut functions = std::mem::take(&mut program.functions);
    let mut flattens = Flattens::new(&program.classes, &functions, safe);
    let worker = program.worker.map(|worker| [worker.start.0, worker.stop.0]);
    for function in std::iter::once(program.main.0).chain(worker.into_iter().flatten()) {
        flattens.called_from_outside(function);
    }
    for (index, function) in functions.iter_mut().enumerate() {
        flattens.function(index, function);
    }
    let left = flattens.settle(program, &functions);
    flattens.decide(&program.classes);
    flattens.writes = true;
    flattens.fresh.reverse();
    let mut changed = Vec::with_capacity(functions.len());
    for (index, function) in functions.iter_mut().enumerate() {
        let before = flattens.changes;
        flattens.function(index, function);
        flattens.types(index, function);
        changed.push(flattens.changes > before);
    }
    for (index, (class, fields)) in program.classes.iter_mut().zip(&flattens.fields).enumerate() {
        if !left[index] {
            let taken = |function: FunctionId| flattens.changed_signature(function.0);
            unreached(class, &taken);
        }
        for (kind, node) in class.fields.iter_mut().zip(fields) {
            if let Some(node) = node {
                *kind = flattens.kind(*node, *kind);
            }
        }
    }
    program.functions = functions;
    drop_copies(program, originals, &copied, &changed);
}

/// Whether the program's own code is all that reads and makes its objects: none is made or called by a name that is
/// known only while it runs.
fn is_known(program: &Program) -> bool {
    if program.classes.iter().any(|class| class.numbered || class.destructs) {
        return false;
    }
    let mut known = true;
    for function in &program.functions {
        crate::walk::each_in(&function.body, &mut |node| {
            let crate::walk::Node::Expression(expression) = node else {
                return;
            };
            known &= match expression {
                Expression::Runtime(symbol, ..) | Expression::Given(symbol, ..) | Expression::Mutate(symbol, ..) => {
                    !["sharp_new", "sharp_call"].iter().any(|start| symbol.starts_with(start))
                }
                Expression::Named(..) | Expression::Called(..) | Expression::Gave(..) => false,
                _ => true,
            };
        });
    }

    known
}

/// Takes out of a class whose objects no unknown code gets what only such code reads or calls.
fn unreached(class: &mut Class, taken: &dyn Fn(FunctionId) -> bool) {
    class.json = None;
    class.writes = None;
    class.keyed = None;
    class.inherited.retain(|(_, method)| !taken(*method));
    class.restricted.retain(|(method, _)| !taken(*method));
    class.signatures.retain(|(method, _)| !taken(*method));
    for property in &mut class.properties {
        property.word = None;
        property.set = None;
    }
}

/// Whether each function, as a constructor, does nothing with the object it is given but read and write its fields.
fn constructors(program: &Program) -> Vec<bool> {
    let is_safe = |function: &Function| {
        // A write of a field whose value takes work holds the object in a local of its own first.
        let mut names = vec![Local(0)];
        crate::walk::each_in(&function.body, &mut |node| {
            if let crate::walk::Node::Expression(Expression::Assign(name, value)) = node
                && **value == Expression::Local(Local(0))
            {
                names.push(*name);
            }
        });
        let this = |mut expression: &Expression| {
            if let Expression::Assign(_, value) = expression {
                expression = value;
            }

            matches!(expression, Expression::Local(name) if names.contains(name))
        };
        let (mut seen, mut known) = (0usize, 0usize);
        crate::walk::each_in(&function.body, &mut |node| {
            if let crate::walk::Node::Statement(Statement::Evaluate(Expression::Initialize(object, ..))) = node {
                known += usize::from(this(object));
            }
            let crate::walk::Node::Expression(expression) = node else {
                return;
            };
            match expression {
                Expression::Field(object, ..) | Expression::SetField(object, ..) => known += usize::from(this(object)),
                Expression::Local(name) if names.contains(name) => seen += 1,
                // No other write is of the object.
                Expression::Assign(Local(0), _) => seen += 1,
                Expression::Replace(name, _) | Expression::Address(name) if names.contains(name) => seen += 1,
                _ => {}
            }
        });

        seen == known && !function.asynchronous && function.yields.is_none()
    };

    program.functions.iter().map(is_safe).collect()
}

/// Whether an object of the class can be held as its fields, as its declaration says.
fn may_be_flat(class: &Class) -> bool {
    class.cases.is_empty()
        && class.exception.is_none()
        && class.late.is_empty()
        && !class.interface
        && !class.fields.contains(&Type::Mixed)
        && class.fields.iter().any(|kind| !matches!(kind, Type::Bool | Type::MaybeBool))
}

/// Gives each call of a function that is no method a copy of its own, and says for each copy what it was made of.
fn copy_calls(program: &mut Program) -> Vec<usize> {
    let mut copied = Vec::new();
    let originals = program.functions.len();
    let for_every: Vec<bool> = program.functions.iter().map(is_copied).collect();
    let mut depth = vec![0usize; originals];
    let mut index = 0;
    while index < program.functions.len() {
        let mut body = std::mem::take(&mut program.functions[index].body);
        let of = if index < originals { index } else { copied[index - originals] };
        // What one of these functions calls is copied where the function is, so it has no call of its own to copy.
        if (index >= originals || !for_every[index]) && depth[index] < DEEP {
            each_call(&mut body, &mut |called: &mut FunctionId| {
                if called.0 >= originals || !for_every[called.0] || called.0 == of || copied.len() >= COPIES {
                    return;
                }
                let copy = program.functions[called.0].clone();
                copied.push(called.0);
                depth.push(depth[index] + 1);
                called.0 = program.functions.len();
                program.functions.push(copy);
            });
        }
        program.functions[index].body = body;
        index += 1;
    }

    copied
}

/// Whether the function is one of the library's for every `List`, short, and takes one or a function value.
fn is_copied(function: &Function) -> bool {
    let takes = function.locals[..function.parameters].iter().any(|kind| is_followed(*kind));
    if !takes
        || function.asynchronous
        || function.yields.is_some()
        || function.name.windows(2).any(|pair| pair == b"::")
        || function.body.is_empty()
    {
        return false;
    }
    let mut size = 0;
    crate::walk::each_in(&function.body, &mut |_| size += 1);

    size <= COPIED
}

fn each_call(statements: &mut [Statement], found: &mut dyn FnMut(&mut FunctionId)) {
    for statement in statements {
        each_child(statement, &mut |child| call_in(child, found));
    }
}

fn call_in(child: Child<'_>, found: &mut dyn FnMut(&mut FunctionId)) {
    match child {
        Child::Expression(expression) => {
            if let Expression::Call(called, _) = expression {
                found(called);
            }
            children(expression, &mut |child| call_in(child, found));
        }
        Child::Place(Place::Field(object, ..)) => call_in(Child::Expression(object), found),
        Child::Place(Place::Element(outer, index)) => {
            call_in(Child::Place(outer), found);
            call_in(Child::Expression(index), found);
        }
        Child::Place(Place::Local(_)) => {}
        Child::Statement(statement) => each_call(std::slice::from_mut(statement), found),
        Child::Statements(statements) => each_call(statements, found),
    }
}

/// Calls `found` on what stands directly inside the statement.
fn each_child(statement: &mut Statement, found: &mut dyn FnMut(Child<'_>)) {
    match statement {
        Statement::Yield(value)
        | Statement::Set(_, value)
        | Statement::Evaluate(value)
        | Statement::Throw(value)
        | Statement::Reframe(value)
        | Statement::Return(Some(value)) => found(Child::Expression(value)),
        Statement::Frame(one, two) | Statement::Message(one, two) => {
            found(Child::Expression(one));
            found(Child::Expression(two));
        }
        Statement::Record { line, value, .. } => {
            found(Child::Expression(line));
            found(Child::Expression(value));
        }
        Statement::WriteLine(parts) | Statement::Respond(parts) => {
            for part in parts {
                if let Part::Int(value) | Part::Value(value) = part {
                    found(Child::Expression(value));
                }
            }
        }
        Statement::If { condition, then, otherwise } => {
            found(Child::Expression(condition));
            found(Child::Statements(then));
            found(Child::Statements(otherwise));
        }
        Statement::Loop { condition, body, step, .. } => {
            found(Child::Expression(condition));
            found(Child::Statements(body));
            found(Child::Statements(step));
        }
        Statement::Clear(place) => found(Child::Place(place)),
        Statement::Append(place, value)
        | Statement::ArrayPush(place, value)
        | Statement::ArrayIncrement(place, value) => {
            found(Child::Place(place));
            found(Child::Expression(value));
        }
        Statement::ArraySet(place, key, value) => {
            found(Child::Place(place));
            found(Child::Expression(key));
            found(Child::Expression(value));
        }
        Statement::ForEach { body, .. } => found(Child::Statements(body)),
        Statement::Try { body, catches, finally } => {
            found(Child::Statements(body));
            for catch in catches {
                found(Child::Statements(&mut catch.body));
            }
            found(Child::Statements(finally));
        }
        Statement::Start(_)
        | Statement::Resume(_)
        | Statement::Label(_)
        | Statement::Goto(_)
        | Statement::Line(_)
        | Statement::Instance
        | Statement::Shown(_)
        | Statement::Global(_)
        | Statement::Break(_)
        | Statement::Continue(_)
        | Statement::Return(None) => {}
    }
}

/// Has the calls of each copy that is as what it was made of call that, and takes those copies out.
fn drop_copies(program: &mut Program, originals: usize, copied: &[usize], changed: &[bool]) {
    let is_kept = |index: usize| changed[originals + index] || changed[copied[index]];
    let mut places = Vec::with_capacity(copied.len());
    let mut kept = originals;
    for (index, &of) in copied.iter().enumerate() {
        places.push(if is_kept(index) { kept } else { of });
        kept += usize::from(is_kept(index));
    }
    let mut index = 0;
    program.functions.retain(|_| {
        index += 1;
        index <= originals || is_kept(index - 1 - originals)
    });
    for function in &mut program.functions {
        each_call(&mut function.body, &mut |called| {
            if called.0 >= originals {
                called.0 = places[called.0 - originals];
            }
        });
    }
}

/// Whether a value of the type is an object or holds some, whose way to be held is followed.
fn is_followed(kind: Type) -> bool {
    matches!(kind, Type::Object | Type::Tuple(_) | Type::Function(_) | Type::List(Element::Counted))
}

/// A read or a write of a field of an object, by the class the code knows the object as.
struct Access {
    object: Node,
    class: usize,
    field: usize,
}

/// A call of what an object's class has in a slot.
struct Invoked {
    slot: usize,
    arguments: Vec<Option<Node>>,
    gives: Node,
}

struct Flattens {
    parents: Vec<Node>,
    /// How many nodes share each root.
    sizes: Vec<usize>,
    known: Vec<Known>,
    /// The node of each local of each function, of each result and of each field, where one is followed.
    locals: Vec<Vec<Option<Node>>>,
    returns: Vec<Option<Node>>,
    fields: Vec<Vec<Option<Node>>>,
    /// The classes whose objects can be held as their fields.
    may_be_flat: Vec<bool>,
    /// Whether each function does nothing with its object but read and write its fields.
    safe: Vec<bool>,
    accesses: Vec<Access>,
    invoked: Vec<Invoked>,
    /// The nodes made for expressions, in the order the walk makes them, which the second walk takes them in.
    fresh: Vec<Node>,
    decided: HashMap<Node, Type>,
    /// Whether this walk writes what the first one found.
    writes: bool,
    changes: usize,
    at: usize,
}

impl Flattens {
    fn new(classes: &[Class], functions: &[Function], safe: Vec<bool>) -> Self {
        let mut made = Self {
            parents: Vec::new(),
            sizes: Vec::new(),
            known: Vec::new(),
            locals: Vec::new(),
            returns: Vec::new(),
            fields: Vec::new(),
            may_be_flat: classes.iter().map(may_be_flat).collect(),
            safe,
            accesses: Vec::new(),
            invoked: Vec::new(),
            fresh: Vec::new(),
            decided: HashMap::default(),
            writes: false,
            changes: 0,
            at: 0,
        };
        for function in functions {
            let locals = function.locals.iter().map(|kind| made.node_of(*kind)).collect();
            made.locals.push(locals);
            let returns = function.returns.and_then(|kind| made.node_of(kind));
            made.returns.push(returns);
        }
        for class in classes {
            let fields = class.fields.iter().map(|kind| made.node_of(*kind)).collect();
            made.fields.push(fields);
            // A read tells one that no code has written by its null.
            for unset in &class.late {
                let field = made.fields.last().and_then(|fields: &Vec<_>| fields.get(unset.field).copied().flatten());
                made.pin(field);
            }
        }

        made
    }

    fn node(&mut self) -> Node {
        self.parents.push(self.parents.len());
        self.sizes.push(1);
        self.known.push(Known::default());

        self.parents.len() - 1
    }

    fn node_of(&mut self, kind: Type) -> Option<Node> {
        is_followed(kind).then(|| self.node())
    }

    /// The node of a value the expression that is walked makes.
    fn made(&mut self) -> Node {
        if self.writes {
            return self.fresh.pop().unwrap_or_default();
        }
        let node = self.node();
        self.fresh.push(node);

        node
    }

    fn root(&self, mut node: Node) -> Node {
        while self.parents[node] != node {
            node = self.parents[node];
        }

        node
    }

    fn know(&mut self, node: Node) -> &mut Known {
        let root = self.root(node);

        &mut self.known[root]
    }

    /// Has the two share one node, as a value moves between them.
    fn join(&mut self, one: Node, other: Node) {
        if self.writes {
            return;
        }
        let mut pending = vec![(one, other)];
        while let Some((one, other)) = pending.pop() {
            let (one, other) = (self.root(one), self.root(other));
            if one == other {
                continue;
            }
            let (one, other) = if self.sizes[one] < self.sizes[other] { (other, one) } else { (one, other) };
            self.parents[other] = one;
            self.sizes[one] += self.sizes[other];
            let taken = std::mem::take(&mut self.known[other]);
            let known = &mut self.known[one];
            known.pinned |= taken.pinned;
            known.leaves |= taken.leaves;
            known.arrives |= taken.arrives;
            for class in taken.classes {
                if !known.classes.contains(&class) {
                    known.classes.push(class);
                }
            }
            match (known.element, taken.element) {
                (Some(one), Some(other)) => pending.push((one, other)),
                (None, element) => known.element = element,
                _ => {}
            }
        }
    }

    /// A value of `from` moves to `to`.
    fn moves(&mut self, from: Option<Node>, to: Option<Node>) {
        match (from, to) {
            (Some(from), Some(to)) => self.join(to, from),
            (Some(node), None) | (None, Some(node)) => self.leaves(Some(node)),
            (None, None) => {}
        }
    }

    fn pin(&mut self, node: Option<Node>) {
        if let Some(node) = node.filter(|_| !self.writes) {
            self.know(node).pinned = true;
        }
    }

    fn leaves(&mut self, node: Option<Node>) {
        if let Some(node) = node.filter(|_| !self.writes) {
            self.know(node).leaves = true;
        }
    }

    /// A value from code that is not known.
    fn unknown(&mut self) -> Option<Node> {
        let node = self.made();
        if !self.writes {
            let known = self.know(node);
            known.arrives = true;
            known.leaves = true;
        }

        Some(node)
    }

    fn element(&mut self, list: Option<Node>) -> Option<Node> {
        let list = self.root(list?);
        if self.known[list].element.is_none() && !self.writes {
            let element = self.node();
            self.known[list].element = Some(element);
        }

        self.known[list].element
    }

    fn of_class(&mut self, class: usize) -> Node {
        let node = self.made();
        if !self.writes {
            self.know(node).classes.push(class);
        }

        node
    }

    fn access(&mut self, object: Option<Node>, class: usize, field: usize) {
        if let Some(object) = object.filter(|_| !self.writes) {
            self.accesses.push(Access { object, class, field });
        }
    }

    fn function(&mut self, index: usize, function: &mut Function) {
        self.at = index;
        if !self.writes && (function.asynchronous || function.yields.is_some()) {
            for local in self.locals[index].clone() {
                self.pin(local);
            }
            self.pin(self.returns[index]);
        }
        self.statements(&mut function.body);
    }

    fn statements(&mut self, statements: &mut [Statement]) {
        for statement in statements {
            self.statement(statement);
        }
    }

    fn statement(&mut self, statement: &mut Statement) {
        match statement {
            Statement::Set(local, value) => {
                let value = self.expression(value);
                self.moves(value, self.locals[self.at][local.0]);
            }
            Statement::Evaluate(value) => {
                self.expression(value);
            }
            Statement::Return(Some(value)) => {
                let value = self.expression(value);
                self.moves(value, self.returns[self.at]);
            }
            Statement::Append(place, value) => {
                let list = self.place(place);
                let value = self.expression(value);
                let element = self.element(list);
                self.moves(value, element);
            }
            Statement::If { .. } | Statement::Loop { .. } | Statement::WriteLine(_) | Statement::Respond(_) => {
                each_child(statement, &mut |child| self.child(child));
            }
            Statement::Try { body, catches, finally } => {
                self.statements(body);
                for catch in catches {
                    if let Some(local) = catch.local {
                        self.foreign(local);
                    }
                    self.statements(&mut catch.body);
                }
                self.statements(finally);
            }
            Statement::ForEach { array, key, value, body, .. } => {
                for local in [Some(*array), *key, Some(*value)].into_iter().flatten() {
                    self.foreign(local);
                }
                self.statements(body);
            }
            Statement::Global(locals) => {
                for (_, local) in locals.iter() {
                    self.foreign(*local);
                }
            }
            _ => each_child(statement, &mut |child| self.given_up(child)),
        }
    }

    /// The local holds what code that is not known gives it.
    fn foreign(&mut self, local: Local) {
        if let Some(node) = self.locals[self.at][local.0].filter(|_| !self.writes) {
            let known = self.know(node);
            known.arrives = true;
            known.leaves = true;
        }
    }

    /// Walks what a statement or an expression reads alone.
    fn child(&mut self, child: Child<'_>) {
        match child {
            Child::Expression(expression) => {
                self.expression(expression);
            }
            Child::Place(place) => {
                self.place(place);
            }
            Child::Statement(statement) => self.statement(statement),
            Child::Statements(statements) => self.statements(statements),
        }
    }

    /// Walks what an expression gives to code that is not known.
    fn given_up(&mut self, child: Child<'_>) {
        match child {
            Child::Expression(expression) => {
                let node = self.expression(expression);
                self.leaves(node);
            }
            Child::Place(place) => {
                let node = self.place(place);
                if let Some(node) = node.filter(|_| !self.writes) {
                    let known = self.know(node);
                    known.leaves = true;
                    known.arrives = true;
                }
            }
            child => self.child(child),
        }
    }

    /// The node of what the place holds.
    fn place(&mut self, place: &mut Place) -> Option<Node> {
        match place {
            Place::Local(local) => self.locals[self.at][local.0],
            Place::Field(object, class, field) => {
                let object = self.expression(object);
                self.pin(object);
                self.access(object, class.0, *field);

                self.fields[class.0][*field]
            }
            Place::Element(outer, index) => {
                let outer = self.place(outer);
                self.expression(index);

                self.element(outer)
            }
        }
    }

    /// Writes how a value of the node is held in the place of `kind`.
    fn write(&mut self, node: Option<Node>, kind: &mut Type) {
        if let Some(node) = node.filter(|_| self.writes) {
            let written = self.kind(node, *kind);
            self.changes += usize::from(written != *kind);
            *kind = written;
        }
    }

    /// The fields an object of the node is held as.
    fn held(&self, node: Option<Node>) -> Option<Flat> {
        match self.decided.get(&self.root(node?)) {
            Some(Type::Struct(flat)) if self.writes => Some(*flat),
            _ => None,
        }
    }

    fn arguments(&mut self, called: FunctionId, first: usize, arguments: &mut [Expression]) {
        for (index, argument) in arguments.iter_mut().enumerate() {
            let argument = self.expression(argument);
            let parameter = self.locals[called.0].get(first + index).copied().flatten();
            self.moves(argument, parameter);
        }
    }

    /// Walks the expression, and gives the node of its value where it is followed.
    fn expression(&mut self, expression: &mut Expression) -> Option<Node> {
        match expression {
            Expression::Local(local) => self.locals[self.at][local.0],
            Expression::Assign(local, value) | Expression::Replace(local, value) => {
                let held = self.locals[self.at][local.0];
                let value = self.expression(value);
                self.moves(value, held);

                held
            }
            Expression::Then(first, second) => {
                self.expression(first);

                self.expression(second)
            }
            Expression::At(_, value) => self.expression(value),
            Expression::Around(before, value, after) => {
                self.statements(before);
                let value = self.expression(value);
                self.statements(after);

                value
            }
            Expression::Conditional(condition, then, otherwise) => {
                self.expression(condition);
                let then = self.expression(then);
                let otherwise = self.expression(otherwise);
                self.moves(then, otherwise);

                then
            }
            Expression::New(class, constructor, arguments) => {
                let node = self.of_class(class.0);
                self.arguments(*constructor, 1, arguments);
                // A copy of a constructor is as its original, and no constructor has one.
                if !self.safe.get(constructor.0).copied().unwrap_or_default() {
                    self.pin(Some(node));
                }
                if !self.writes {
                    // The constructor writes the fields of the object it is given.
                    if let Some(this) = self.locals[constructor.0].first().copied().flatten() {
                        let known = self.know(this);
                        known.pinned = true;
                        if !known.classes.contains(&class.0) {
                            known.classes.push(class.0);
                        }
                    }
                }
                if let Some(flat) = self.held(Some(node)) {
                    self.changes += 1;
                    *expression = Expression::Value(flat, *constructor, std::mem::take(arguments));
                }

                Some(node)
            }
            Expression::Initialize(object, class, values) => {
                let made = matches!(**object, Expression::Allocate(made) if made == *class);
                let copied = matches!(**object, Expression::Copy(made, _) if made == *class);
                let node = if made { Some(self.of_class(class.0)) } else { self.expression(object) };
                if !made && !copied {
                    self.pin(node);
                }
                for (field, value) in values.iter_mut() {
                    let value = self.expression(value);
                    self.moves(value, self.fields[class.0][*field]);
                    self.access(node, class.0, *field);
                }
                if let Some(flat) = self.held(node) {
                    self.changes += 1;
                    let from = (!made).then(|| Box::new(std::mem::replace(&mut **object, Expression::Int(0))));
                    *expression = Expression::Fields(flat, from, std::mem::take(values));
                }

                node
            }
            Expression::Allocate(class) | Expression::Case(class, _) | Expression::Statics(class) => {
                let node = Some(self.of_class(class.0));
                self.pin(node);

                node
            }
            Expression::Copy(class, source) => {
                let node = self.of_class(class.0);
                let from = self.expression(source);
                self.moves(from, Some(node));
                if self.held(Some(node)).is_some() {
                    let source = std::mem::replace(&mut **source, Expression::Int(0));
                    *expression = source;
                }

                Some(node)
            }
            Expression::Field(object, class, field) => {
                let from = self.expression(object);
                self.access(from, class.0, *field);
                let node = self.fields[class.0][*field];
                if self.held(from).is_some() {
                    let object = std::mem::replace(&mut **object, Expression::Int(0));
                    *expression = Expression::Part(Box::new(object), *field);
                }

                node
            }
            Expression::SetField(object, class, field, value) => {
                let to = self.expression(object);
                self.pin(to);
                self.access(to, class.0, *field);
                let node = self.fields[class.0][*field];
                let value = self.expression(value);
                self.moves(value, node);

                node
            }
            Expression::Invoke(slot, returns, arguments) => {
                let nodes: Vec<_> = arguments.iter_mut().map(|argument| self.expression(argument)).collect();
                self.pin(nodes.first().copied().flatten());
                let gives = self.made();
                if let Some(returns) = returns.as_mut() {
                    self.write(Some(gives), returns);
                }
                if !self.writes {
                    self.invoked.push(Invoked { slot: *slot, arguments: nodes, gives });
                }

                returns.filter(|kind| is_followed(*kind) || self.writes).map(|_| gives)
            }
            Expression::Call(called, arguments) => {
                let called = *called;
                self.arguments(called, 0, arguments);

                self.returns[called.0]
            }
            Expression::Throw(exception, kind) => {
                let exception = self.expression(exception);
                self.leaves(exception);
                let node = self.made();
                self.write(Some(node), kind);

                (self.writes || is_followed(*kind)).then_some(node)
            }
            Expression::Leave(statement, kind) => {
                self.statement(statement);
                let node = self.made();
                self.write(Some(node), kind);

                (self.writes || is_followed(*kind)).then_some(node)
            }
            Expression::List(element, values) => {
                let list = self.made();
                let held = self.element(Some(list));
                for value in values {
                    let value = self.expression(value);
                    if *element == Element::Counted {
                        self.moves(value, held);
                    } else {
                        self.leaves(value);
                    }
                }
                if *element != Element::Counted {
                    return None;
                }
                let mut kind = Type::List(*element);
                self.write(Some(list), &mut kind);
                if let Type::List(written) = kind {
                    *element = written;
                }

                Some(list)
            }
            Expression::Index(list, index, kind) => {
                let list = self.expression(list);
                self.expression(index);
                if !is_followed(*kind) {
                    self.pin(list);

                    return None;
                }
                let node = self.element(list);
                self.write(node, kind);

                node
            }
            Expression::SetElement(place, index, value) => {
                let list = self.place(place);
                self.expression(index);
                let value = self.expression(value);
                let element = self.element(list);
                self.moves(value, element);

                element
            }
            Expression::Count(list) => {
                self.expression(list);

                None
            }
            Expression::Null(kind) => {
                let node = self.made();
                // A `List` stays a reference, which can be null.
                if !matches!(kind, Type::List(_)) {
                    self.pin(Some(node));
                }
                self.write(Some(node), kind);

                (self.writes || is_followed(*kind)).then_some(node)
            }
            Expression::IsNull(value) => {
                let node = self.expression(value);
                if let Some(node) = node.filter(|_| !self.writes)
                    && self.know(node).element.is_none()
                {
                    self.pin(Some(node));
                }

                None
            }
            Expression::Binary(_, _, one, two) => {
                for side in [one, two] {
                    let side = self.expression(side);
                    self.pin(side);
                }

                None
            }
            Expression::Parsed(_, value, fits, problems) => {
                let value = self.expression(value);
                self.leaves(value);
                self.foreign(*fits);
                self.foreign(*problems);

                None
            }
            Expression::Address(local) => {
                self.foreign(*local);

                None
            }
            Expression::Int(_)
            | Expression::Float(_)
            | Expression::Bool(_)
            | Expression::Text(_)
            | Expression::Join(_)
            | Expression::IntToText(_)
            | Expression::Unary(..)
            | Expression::And(..)
            | Expression::Or(..)
            | Expression::IntToFloat(_)
            | Expression::FloatToInt(_)
            | Expression::TextLength(_)
            | Expression::Facts
            | Expression::Pause => {
                children(expression, &mut |child| self.child(child));

                None
            }
            Expression::Runtime(symbol, gives, arguments) | Expression::Given(symbol, gives, arguments)
                if let Some(renamed) = renamed(symbol) =>
            {
                let nodes: Vec<_> = arguments.iter_mut().map(|argument| self.expression(argument)).collect();
                let list = nodes.first().copied().flatten();
                for other in nodes.into_iter().skip(1) {
                    self.leaves(other);
                }
                if self.element(list).is_some_and(|element| self.held(Some(element)).is_some()) {
                    *symbol = renamed;
                    self.changes += 1;
                }
                if *gives != Type::List(Element::Counted) {
                    return None;
                }
                if !symbol.starts_with("sharp_list_chunk") {
                    self.write(list, gives);

                    return list;
                }
                let runs = self.made();
                let run = self.element(Some(runs));
                self.moves(list, run);

                Some(runs)
            }
            Expression::Mutate(symbol, place, arguments, gives) if let Some(renamed) = renamed(symbol) => {
                let list = self.place(place);
                let element = self.element(list);
                for argument in arguments {
                    let value = self.expression(argument);
                    if value.is_some() {
                        let to = if symbol.starts_with("sharp_list_extend") { list } else { element };
                        self.moves(value, to);
                    }
                }
                if self.held(element).is_some() {
                    *symbol = renamed;
                    self.changes += 1;
                }
                let gives = gives.as_mut().filter(|gives| is_followed(**gives))?;
                self.write(element, gives);

                element
            }
            Expression::ListJoin(element, one, two) if *element == Element::Counted => {
                let one = self.expression(one);
                let two = self.expression(two);
                self.moves(one, two);
                let mut kind = Type::List(*element);
                self.write(one, &mut kind);
                if let Type::List(written) = kind {
                    *element = written;
                }

                one
            }
            Expression::Sorted(order, kind, list, by) => {
                let order = order.0;
                let list = self.expression(list);
                let by = self.expression(by);
                self.moves(by, self.locals[order][0]);
                let element = self.element(list);
                for value in [1, 2] {
                    self.moves(element, self.locals[order][value]);
                }
                self.write(element, kind);

                list
            }
            Expression::Parallel(called, ..) => {
                let called = *called;
                children(expression, &mut |child| self.given_up(child));
                self.called_from_outside(called.0);

                self.unknown()
            }
            _ => {
                children(expression, &mut |child| self.given_up(child));

                self.unknown()
            }
        }
    }

    /// Code that is not known calls the function.
    fn called_from_outside(&mut self, function: usize) -> bool {
        if self.writes {
            return false;
        }
        // The locals that are no parameters hold more values as objects than they need to, which is no fault.
        let nodes: Vec<Node> = self.locals[function].iter().flatten().copied().collect();
        let mut changed = false;
        for node in nodes {
            let known = self.know(node);
            changed |= !known.arrives || !known.leaves;
            known.arrives = true;
            known.leaves = true;
        }
        if let Some(node) = self.returns[function] {
            let known = self.know(node);
            changed |= !known.leaves;
            known.leaves = true;
        }

        changed
    }

    /// Whether the function takes or gives a value another way than before.
    fn changed_signature(&self, function: usize) -> bool {
        let nodes = self.locals[function].iter().chain([&self.returns[function]]).flatten();

        nodes.into_iter().any(|node| self.decided.contains_key(&self.root(*node)))
    }

    /// Follows what is known of each node to what it holds, until nothing changes.
    fn settle(&mut self, program: &Program, functions: &[Function]) -> Vec<bool> {
        let mut outside = vec![false; functions.len()];
        let mut left = vec![false; program.classes.len()];
        let mut changed = true;
        while changed {
            changed = false;
            for access in std::mem::take(&mut self.accesses) {
                let object = self.root(access.object);
                let field = self.fields[access.class][access.field];
                if self.known[object].arrives
                    && let Some(field) = field
                {
                    let known = self.know(field);
                    changed |= !known.arrives || !known.leaves;
                    known.arrives = true;
                    known.leaves = true;
                }
                // The code knows the object as a class that its own one extends, whose fields come first in it.
                for class in self.known[object].classes.clone() {
                    let own = self.fields[class].get(access.field).copied().flatten();
                    if let (Some(field), Some(own)) = (field, own)
                        && self.root(field) != self.root(own)
                    {
                        self.join(field, own);
                        changed = true;
                    }
                }
                self.accesses.push(access);
            }
            for call in std::mem::take(&mut self.invoked) {
                let object = call.arguments.first().copied().flatten().map(|node| self.root(node));
                let known = object.map(|object| self.known[object].clone()).unwrap_or_default();
                if object.is_none() || known.arrives {
                    for node in call.arguments.iter().flatten().chain([&call.gives]) {
                        let known = self.know(*node);
                        changed |= !known.arrives || !known.leaves;
                        known.arrives = true;
                        known.leaves = true;
                    }
                }
                for class in known.classes {
                    let Some(Some(method)) = program.classes[class].methods.get(call.slot) else {
                        continue;
                    };
                    for (index, argument) in call.arguments.iter().enumerate() {
                        let parameter = self.locals[method.0].get(index).copied().flatten();
                        changed |= self.joins(*argument, parameter);
                    }
                    if let Some(gives) = self.returns[method.0] {
                        changed |= self.joins(Some(gives), Some(call.gives));
                    }
                }
                self.invoked.push(call);
            }
            for node in 0..self.parents.len() {
                if self.parents[node] != node {
                    continue;
                }
                let known = self.known[node].clone();
                if let Some(element) = known.element
                    && (known.pinned || known.leaves || known.arrives)
                {
                    let held = self.know(element);
                    changed |= !held.pinned || known.leaves && !held.leaves || known.arrives && !held.arrives;
                    held.pinned = true;
                    held.leaves |= known.leaves;
                    held.arrives |= known.arrives;
                }
                if !known.leaves {
                    continue;
                }
                for class in known.classes {
                    if std::mem::replace(&mut left[class], true) {
                        continue;
                    }
                    changed = true;
                    for field in self.fields[class].clone().into_iter().flatten() {
                        let known = self.know(field);
                        known.leaves = true;
                        known.arrives = true;
                    }
                    for method in methods_of(&program.classes[class]) {
                        if !std::mem::replace(&mut outside[method], true) {
                            self.called_from_outside(method);
                        }
                    }
                }
            }
        }

        left
    }

    /// [`Self::moves`] once the walk is done, which says whether that changed anything.
    fn joins(&mut self, one: Option<Node>, other: Option<Node>) -> bool {
        let (Some(one), Some(other)) = (one, other) else {
            let Some(node) = one.or(other) else {
                return false;
            };

            return !std::mem::replace(&mut self.know(node).leaves, true);
        };
        let same = self.root(one) == self.root(other);
        self.join(one, other);

        !same
    }

    /// The class of the objects of the node, where each can be held as its fields.
    fn class_of(&self, node: Node) -> Option<usize> {
        let known = &self.known[self.root(node)];
        let kept = known.pinned || known.leaves || known.arrives || known.element.is_some();
        let [class] = known.classes.as_slice() else {
            return None;
        };

        (!kept && self.may_be_flat[*class]).then_some(*class)
    }

    /// How an object of the class is held as its fields, or the class that has to stay one of objects: this one, where
    /// its fields take too much, or one that holds itself.
    fn flat(&self, classes: &[Class], class: usize, within: &mut Vec<usize>) -> Result<Flat, usize> {
        if within.contains(&class) {
            return Err(class);
        }
        within.push(class);
        let mut fields = classes[class].fields.clone();
        for (kind, node) in fields.iter_mut().zip(&self.fields[class]) {
            if let Some(held) = node.and_then(|node| self.class_of(node)) {
                *kind = Type::Struct(self.flat(classes, held, within)?);
            }
        }
        within.pop();
        let flat = Flat { class, fields: Vec::leak(fields) };
        let (words, counted) = flat.words();

        if words <= WORDS && counted.count_ones() <= COUNTED { Ok(flat) } else { Err(class) }
    }

    /// Decides how the values of each node are held.
    fn decide(&mut self, classes: &[Class]) {
        let mut flats: Vec<Option<Flat>> = vec![None; classes.len()];
        let mut class = 0;
        while class < classes.len() {
            if self.may_be_flat[class] {
                match self.flat(classes, class, &mut Vec::new()) {
                    Ok(flat) => flats[class] = Some(flat),
                    // What holds the class holds a reference then, so each is worked out again.
                    Err(kept) => {
                        self.may_be_flat[kept] = false;
                        flats[kept] = None;
                        class = 0;
                        continue;
                    }
                }
            }
            class += 1;
        }
        for node in 0..self.parents.len() {
            if self.parents[node] == node
                && let Some(flat) = self.class_of(node).and_then(|class| flats[class])
            {
                self.decided.insert(node, Type::Struct(flat));
            }
        }
        for node in 0..self.parents.len() {
            if self.parents[node] == node
                && let Some(element) = self.known[node].element
                && let Some(Type::Struct(flat)) = self.decided.get(&self.root(element)).copied()
            {
                self.decided.insert(node, Type::List(Element::Flat(flat)));
            }
        }
    }

    fn kind(&self, node: Node, kind: Type) -> Type {
        self.decided.get(&self.root(node)).copied().unwrap_or(kind)
    }

    /// Writes how the function's locals and its result are held.
    fn types(&mut self, index: usize, function: &mut Function) {
        for (local, kind) in function.locals.iter_mut().enumerate() {
            self.write(self.locals[index][local], kind);
        }
        if let Some(kind) = &mut function.returns {
            self.write(self.returns[index], kind);
        }
    }
}

/// The runtime's function for a `List` of fields in the place of the one of the symbol, for one of references.
fn renamed(symbol: &str) -> Option<&'static str> {
    LISTS.iter().find(|(of_references, _)| *of_references == symbol).map(|(_, of_fields)| *of_fields)
}

/// Each function that code outside the program's own calls runs on an object of the class.
pub(crate) fn methods_of(class: &Class) -> Vec<usize> {
    let mut found: Vec<usize> = class.methods.iter().flatten().map(|method| method.0).collect();
    found.extend(class.inherited.iter().map(|(_, method)| method.0));
    found.extend(class.writes.iter().map(|method| method.0));
    found.extend(class.keyed.iter().flat_map(|(equal, hash)| [equal.0, hash.0]));
    found.extend(class.properties.iter().flat_map(|property| [property.word, property.set]).flatten().map(|it| it.0));
    let mut read = |held: &JsonRead| {
        if let JsonRead::Call(function) = held {
            found.push(function.0);
        }

        Some(())
    };
    if let Some(json) = &class.json {
        let _ = json.with(&mut read);
    }

    found
}
