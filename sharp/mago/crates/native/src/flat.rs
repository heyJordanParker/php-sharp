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

use crate::mir::Binary;
use crate::mir::CaseValue;
use crate::mir::Class;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Flat;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::JsonRead;
use crate::mir::Local;
use crate::mir::Pack;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::mir::Unary;
use crate::sums::Sums;
use crate::walk::Child;
use crate::walk::children;
use crate::walk::parts;

/// The most words a class's fields take. A larger one costs more to copy than to share.
const WORDS: usize = 8;

/// The most counted references among them, since each holder of the fields counts every one.
const COUNTED: u32 = 3;

/// The most counted references among the fields of a value that lies in a table, which each read of it counts.
const COUNTED_IN_A_TABLE: u32 = 1;

/// The runtime's functions on a `List` of references that it has for one of fields too.
const LISTS: [(&str, &str); 12] = [
    ("sharp_list_reversed_references", "sharp_list_reversed_fields"),
    ("sharp_list_slice_references", "sharp_list_slice_fields"),
    ("sharp_list_sorted_references_by_ints", "sharp_list_sorted_fields_by_ints"),
    ("sharp_list_sorted_references_by_floats", "sharp_list_sorted_fields_by_floats"),
    ("sharp_list_sorted_references_by_texts", "sharp_list_sorted_fields_by_texts"),
    ("sharp_list_sorted_references_by_nullables", "sharp_list_sorted_fields_by_nullables"),
    ("sharp_list_placed_references", "sharp_list_placed_fields"),
    ("sharp_list_extend_references", "sharp_list_extend_fields"),
    ("sharp_list_clear_references", "sharp_list_clear_fields"),
    ("sharp_list_remove_at_references", "sharp_list_remove_at_fields"),
    ("sharp_list_insert_references", INSERT),
    ("sharp_list_set_references", "sharp_list_set_fields"),
];

/// The insertion of an element that is its fields, which the runtime takes the place of.
pub(crate) const INSERT: &str = "sharp_list_insert_fields";

/// How large a function is copied for a call of it, in expressions, how deep copies call copies, and how many there are.
const COPIED: usize = 160;
const DEEP: usize = 3;
const COPIES: usize = 4096;

type Node = usize;

/// What is known of the values that reach a node.
#[derive(Debug, Clone, Default)]
struct Known {
    /// The node of a `List`'s elements, or of a table's keys that are objects.
    element: Option<Node>,
    /// What is known of a `Map` or a `Set`, where the values are some.
    table: Option<Table>,
    /// The classes of the objects.
    classes: Vec<usize>,
    /// Something needs an object, or a `List` of them, here.
    pinned: bool,
    /// Code that is not known takes the value, and what it holds, too.
    leaves: bool,
    /// The value comes from code that is not known.
    arrives: bool,
    /// The value can be null.
    nullable: bool,
}

/// What the code does with a `Map` or a `Set` says of its entries.
#[derive(Debug, Clone, Copy)]
struct Table {
    /// The type of a key, once the code gives one: a table that is made empty says nothing of it.
    key: Option<Type>,
    values: Element,
    /// Whether it has values.
    is_map: bool,
    /// Whether each value is a `string`.
    texts: bool,
    /// The node of the values that are objects or hold some.
    value: Option<Node>,
}

/// Holds what can be held as its fields so, in the whole program.
pub(crate) fn flatten(program: &mut Program) {
    if !is_known(program) {
        return;
    }
    let plain_keys = crate::fuse::plain_keys(program);
    let sums = crate::sums::sums(program);
    let safe = constructors(program);
    let originals = program.functions.len();
    let copied = copy_calls(program);
    let mut functions = std::mem::take(&mut program.functions);
    let mut flattens = Flattens::new(&program.classes, &functions, sums, safe, plain_keys);
    let worker = program.worker.as_ref().map(|worker| [worker.start.0, worker.stop.0]);
    for function in std::iter::once(program.main.0).chain(worker.into_iter().flatten()) {
        flattens.called_from_outside(function);
    }
    for (index, function) in functions.iter_mut().enumerate() {
        flattens.function(index, function);
    }
    let left = flattens.decide(program, &functions);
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
        // A call of what an object has in a slot is given the object, so none may name a function that takes its fields.
        for method in &mut class.methods {
            *method = method.filter(|method| !flattens.takes_fields(method.0));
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
pub(crate) fn is_known(program: &Program) -> bool {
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
        && !class.fields.is_empty()
}

/// The values of the fields of each case that is one object of an enum with data.
fn values(classes: &[Class], sums: &Sums) -> HashMap<(usize, usize), Vec<(usize, Expression)>> {
    let mut values = HashMap::default();
    for (index, class) in classes.iter().enumerate().filter(|(index, _)| sums.is_case(*index)) {
        for (case, held) in class.cases.iter().enumerate() {
            let held = held.iter().enumerate().map(|(field, value)| {
                let value = match value {
                    CaseValue::Int(value) => Expression::Int(*value),
                    CaseValue::Text(value) => Expression::Text(value.clone()),
                };

                (sums.place(index, field), value)
            });
            let number = || vec![(0, Expression::Int(case as i64 + 1))];
            values.insert((index, case), if sums.is_numbered(index) { number() } else { held.collect() });
        }
    }

    values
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
        parts(statement, &mut |child| call_in(child, found));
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
pub(crate) fn is_followed(kind: Type) -> bool {
    matches!(
        kind,
        Type::Object
            | Type::Tuple(_)
            | Type::Function(_)
            | Type::List(Element::Counted | Element::Mixed)
            | Type::Table { .. }
            | Type::Mixed
    )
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
    sums: Sums,
    /// The values of the fields of each case of an enum with data that is one object.
    values: HashMap<(usize, usize), Vec<(usize, Expression)>>,
    /// Whether each function does nothing with its object but read and write its fields.
    safe: Vec<bool>,
    /// The classes whose objects a table tells apart by what they hold alone.
    plain_keys: Vec<bool>,
    accesses: Vec<Access>,
    invoked: Vec<Invoked>,
    /// The two sides of each `==` on objects.
    compared: Vec<[Node; 2]>,
    /// The nodes made for expressions, in the order the walk makes them, which the second walk takes them in.
    fresh: Vec<Node>,
    decided: HashMap<Node, Type>,
    /// Whether this walk writes what the first one found.
    writes: bool,
    changes: usize,
    at: usize,
}

impl Flattens {
    fn new(classes: &[Class], functions: &[Function], sums: Sums, safe: Vec<bool>, plain_keys: Vec<bool>) -> Self {
        let mut made = Self {
            parents: Vec::new(),
            sizes: Vec::new(),
            known: Vec::new(),
            locals: Vec::new(),
            returns: Vec::new(),
            fields: Vec::new(),
            may_be_flat: classes.iter().map(may_be_flat).collect(),
            values: values(classes, &sums),
            sums,
            safe,
            plain_keys,
            accesses: Vec::new(),
            invoked: Vec::new(),
            compared: Vec::new(),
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
        for [class, field, whole, place] in made.sums.fields() {
            made.moves(made.fields[class][field], made.fields[whole][place]);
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
        let node = is_followed(kind).then(|| self.node())?;
        if let Type::Table { values, .. } = kind {
            self.know(node).table = Some(Table::of(values));
        }

        Some(node)
    }

    /// The node of the table's keys of the type, which the code gives or reads, where they are objects.
    fn key(&mut self, table: Option<Node>, kind: Type) -> Option<Node> {
        let table = table?;
        if !self.writes {
            let known = self.know(table);
            known.pinned |= match &mut known.table {
                Some(held) if held.key.is_none_or(|key| key == kind) => {
                    held.key = Some(kind);

                    !matches!(kind, Type::Int | Type::Text | Type::Object)
                }
                _ => true,
            };
        }

        if kind == Type::Object { self.element(Some(table)) } else { None }
    }

    /// The node of the values of the table, of the type where the code knows it, where they are objects or hold some.
    fn value(&mut self, table: Option<Node>, kind: Option<Type>) -> Option<Node> {
        let table = self.root(table?);
        if !self.writes {
            let known = &mut self.known[table];
            let Some(held) = &mut known.table else {
                known.pinned = true;
                return None;
            };
            held.is_map = true;
            held.texts |= kind == Some(Type::Text);
            if held.value.is_none() {
                let value = self.node();
                if let Some(held) = &mut self.known[table].table {
                    held.value = Some(value);
                }
            }
        }
        let value = self.known[table].table.as_ref().and_then(|held| held.value);
        value.filter(|_| kind.is_none_or(is_followed))
    }

    /// The node of the values, one of which a read gives as a `T?` of the type.
    fn value_or_null(&mut self, table: Option<Node>, kind: &mut Type) -> Option<Node> {
        let value = self.value(table, Some(*kind));
        self.may_be_null(value);
        self.write(value, kind);

        value
    }

    /// What the entries of the table are, where only the program's own code reads them.
    fn pack(&mut self, table: Option<Node>) -> Option<Pack> {
        match self.decided.get(&self.root(table?)) {
            Some(Type::Packed(pack)) if self.writes => {
                self.changes += 1;

                Some(*pack)
            }
            _ => None,
        }
    }

    /// Writes that the key of the type is in a table with such entries.
    fn packs(&mut self, table: Option<Node>, kind: &mut Type) {
        if let Some(pack) = self.pack(table) {
            *kind = Type::Packed(pack);
        }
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
            known.nullable |= taken.nullable;
            for class in taken.classes {
                if !known.classes.contains(&class) {
                    known.classes.push(class);
                }
            }
            match (&mut known.table, taken.table) {
                (Some(one), Some(other)) => {
                    known.pinned |= one.values != other.values
                        || one.key.is_some_and(|key| other.key.is_some_and(|other| key != other));
                    one.key = one.key.or(other.key);
                    one.is_map |= other.is_map;
                    one.texts |= other.texts;
                    match (one.value, other.value) {
                        (Some(one), Some(other)) => pending.push((one, other)),
                        (None, value) => one.value = value,
                        _ => {}
                    }
                }
                (None, table) => known.table = table,
                _ => {}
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

    /// The value of the node can be null.
    fn may_be_null(&mut self, node: Option<Node>) {
        if let Some(node) = node.filter(|_| !self.writes) {
            self.know(node).nullable = true;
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
        // The number of a case is no value of its fields.
        if self.sums.is_numbered(class) {
            self.pin(object);
        }
        if let Some(object) = object.filter(|_| !self.writes) {
            self.accesses.push(Access { object, class, field });
        }
    }

    fn function(&mut self, index: usize, function: &mut Function) {
        self.at = index;
        if !self.writes && (function.asynchronous || function.yields.is_some()) {
            for local in self.locals[index].clone().into_iter().chain([self.returns[index]]) {
                // A table is one reference, however its entries are.
                self.pin(local.filter(|local| self.known[self.root(*local)].table.is_none()));
            }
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
            Statement::Clear(place, pack) => {
                let table = self.place(place);
                *pack = self.pack(table);
            }
            Statement::If { .. } | Statement::Loop { .. } => parts(statement, &mut |child| self.child(child)),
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
            _ => parts(statement, &mut |child| self.given_up(child)),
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
                let whole = self.sums.constructors.get(&constructor.0).copied();
                if let Some(whole) = whole.filter(|_| !self.writes) {
                    let (own, other) = (self.locals[constructor.0].clone(), self.locals[whole.0].clone());
                    self.pin(other.first().copied().flatten());
                    for (own, other) in own.into_iter().zip(other).skip(1) {
                        self.moves(own, other);
                    }
                }
                if let Some(flat) = self.held(Some(node)) {
                    self.changes += 1;
                    let constructor = whole.unwrap_or(*constructor);
                    *expression = Expression::Value(flat, constructor, std::mem::take(arguments));
                }

                Some(node)
            }
            Expression::Initialize(object, class, values) => {
                let made = matches!(**object, Expression::Allocate(made) if made == *class);
                let copied = matches!(**object, Expression::Copy(made, _) if made == *class);
                // No code has the object that a constructor made before its fields are written.
                let constructed = matches!(**object, Expression::New(made, ..) if made == *class);
                let node = if made { Some(self.of_class(class.0)) } else { self.expression(object) };
                if !made && !copied && !constructed {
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
                    *expression = match from {
                        Some(from) => Expression::Fields(flat, Some(from), std::mem::take(values)),
                        None => new_of(flat, std::mem::take(values)),
                    };
                }

                node
            }
            Expression::Case(class, case) if self.sums.is_case(class.0) => {
                let node = Some(self.of_class(class.0));
                if let Some(flat) = self.held(node) {
                    self.changes += 1;
                    let values = self.values.get(&(class.0, *case)).cloned().unwrap_or_default();
                    *expression = new_of(flat, values);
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
                    *expression = Expression::Part(Box::new(object), self.sums.place(class.0, *field));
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
                let is_held = matches!(*element, Element::Counted | Element::Mixed);
                for value in values {
                    let value = self.expression(value);
                    if is_held {
                        self.moves(value, held);
                    } else {
                        self.leaves(value);
                    }
                }
                if !is_held {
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
            Expression::Find(list, index, kind) => {
                let list = self.expression(list);
                self.expression(index);
                if !is_followed(*kind) {
                    self.pin(list);

                    return None;
                }
                let node = self.element(list);
                self.may_be_null(node);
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
            // An object that some place holds as a value of any type is as it is held there, if its fields are.
            Expression::Boxed(Type::Object, value) | Expression::Unboxed(Type::Object, value) => {
                let node = self.expression(value);
                if self.held(node).is_some() {
                    *expression = std::mem::replace(&mut **value, Expression::Int(0));
                }

                node.or_else(|| self.unknown())
            }
            Expression::Count(list) => {
                self.expression(list);

                None
            }
            Expression::Table { key, values, entries } => {
                let table = Some(self.made());
                if let Some(node) = table.filter(|_| !self.writes) {
                    self.know(node).table = Some(Table::of(*values));
                }
                for (held, value) in entries {
                    let given = self.expression(held);
                    let keys = self.key(table, *key);
                    self.moves(given, keys);
                    if let Some(value) = value {
                        let given = self.expression(value);
                        let values = self.value(table, None);
                        self.fills(given, values);
                    }
                }
                self.packs(table, key);

                table
            }
            Expression::Lookup(table, key, kind, value) => {
                let table = self.expression(table);
                let given = self.expression(key);
                let keys = self.key(table, *kind);
                self.moves(given, keys);
                self.packs(table, kind);

                self.value_or_null(table, value)
            }
            Expression::Has(table, key, kind) => {
                let table = self.expression(table);
                let given = self.expression(key);
                let keys = self.key(table, *kind);
                self.moves(given, keys);
                self.packs(table, kind);

                None
            }
            Expression::Put(place, key, value, kind) => {
                let table = self.place(place);
                let given = self.expression(key);
                let keys = self.key(table, *kind);
                self.moves(given, keys);
                self.packs(table, kind);
                let value = value.as_mut()?;
                let given = self.expression(value);
                let values = self.value(table, None);
                self.fills(given, values);

                given
            }
            Expression::Remove(place, key, kind) => {
                let table = self.place(place);
                let given = self.expression(key);
                let keys = self.key(table, *kind);
                self.moves(given, keys);
                self.packs(table, kind);

                None
            }
            Expression::Take(place, key, Some(kind), value) => {
                let table = self.place(place);
                let given = self.expression(key);
                let keys = self.key(table, *kind);
                self.moves(given, keys);
                self.packs(table, kind);

                self.value_or_null(table, value)
            }
            Expression::Take(place, index, None, value) => {
                let list = self.place(place);
                self.expression(index);

                if !is_followed(*value) {
                    self.pin(list);

                    return None;
                }
                let node = self.element(list);
                self.write(node, value);

                node
            }
            Expression::Size(table) | Expression::Places(table) => {
                self.expression(table);

                None
            }
            Expression::IsGone(table, place, pack) => {
                let table = self.expression(table);
                self.expression(place);
                *pack = self.pack(table);

                None
            }
            Expression::EntryKey(table, place, kind, pack) => {
                let table = self.expression(table);
                self.expression(place);
                let keys = self.key(table, *kind);
                *pack = self.pack(table);
                self.write(keys, kind);

                keys
            }
            Expression::EntryValue(table, place, kind, pack) => {
                let table = self.expression(table);
                self.expression(place);
                *pack = self.pack(table);
                let value = self.value(table, Some(*kind));
                self.write(value, kind);

                value
            }
            Expression::Keys(table, kind, pack) => {
                let table = self.expression(table);
                let keys = self.key(table, *kind);
                *pack = self.pack(table);

                self.list_of(keys, *kind)
            }
            Expression::Values(table, kind, pack) => {
                let table = self.expression(table);
                let values = self.value(table, Some(*kind));
                *pack = self.pack(table);

                self.list_of(values, *kind)
            }
            Expression::Null(kind) => {
                let node = self.made();
                if let Type::Table { values, .. } = kind
                    && !self.writes
                {
                    self.know(node).table = Some(Table::of(*values));
                }
                self.may_be_null(Some(node));
                self.write(Some(node), kind);

                (self.writes || is_followed(*kind)).then_some(node)
            }
            Expression::IsNull(value) => {
                let node = self.expression(value);
                if let Some(flat) = self.held(node) {
                    let value = std::mem::replace(value, Box::new(Expression::Int(0)));
                    *expression = if self.sums.is_number(flat.class) {
                        let zero = Box::new(Expression::Int(0));

                        Expression::Binary(Binary::Equal, Type::Int, Box::new(Expression::Part(value, 0)), zero)
                    } else if flat.nullable {
                        let is_there = Expression::Part(value, flat.fields.len() - 1);

                        Expression::Unary(Unary::Not, Box::new(is_there))
                    } else {
                        Expression::Then(value, Box::new(Expression::Bool(false)))
                    };
                }

                None
            }
            Expression::Binary(Binary::Equal | Binary::NotEqual, kind @ Type::Object, one, two) => {
                let sides = [self.expression(one), self.expression(two)];
                if let [Some(first), Some(second)] = sides {
                    if !self.writes {
                        self.compared.push([first, second]);
                    }
                    if sides.iter().all(|side| self.held(*side).is_some()) {
                        self.changes += 1;
                        *kind = Type::Int;
                        for side in [one, two] {
                            let number = std::mem::replace(&mut **side, Expression::Int(0));
                            **side = Expression::Part(Box::new(number), 0);
                        }
                    }
                } else {
                    for side in sides {
                        self.pin(side);
                    }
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
                self.write(list, gives);

                list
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
            Expression::ListJoin(element, one, two) if matches!(*element, Element::Counted | Element::Mixed) => {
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
            Expression::Ranked(order, _, list, by) => {
                let order = order.0;
                self.expression(list);
                let by = self.expression(by);
                self.moves(by, self.locals[order][0]);

                None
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

    /// A new list of the elements of the node, which are of the type.
    fn list_of(&mut self, elements: Option<Node>, kind: Type) -> Option<Node> {
        let list = Some(self.made());
        if kind.element() != Element::Counted {
            return None;
        }
        let held = self.element(list);
        if elements.is_some() {
            self.moves(elements, held);
        }

        list
    }

    /// A value goes into a table whose values the node is of. One that no node follows is no object.
    fn fills(&mut self, given: Option<Node>, values: Option<Node>) {
        if given.is_some() {
            self.moves(given, values);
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
    /// Whether the function takes the object it is a method of as its fields.
    fn takes_fields(&self, function: usize) -> bool {
        let object = self.locals[function].first().copied().flatten();

        object.is_some_and(|object| matches!(self.decided.get(&self.root(object)), Some(Type::Struct(_))))
    }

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
                    let above = &program.classes[access.class].name;
                    if self.sums.are_of_one(class, access.class) {
                        continue;
                    }
                    if class != access.class && !program.classes[class].above.contains(above) {
                        // The code asked for the object's class first, so this read never runs on this object.
                        changed |= !std::mem::replace(&mut self.know(object).pinned, true);
                        continue;
                    }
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
            for sides in self.compared.clone() {
                let sides = sides.map(|side| self.root(side));
                let is_number = |side: Node| {
                    let known = &self.known[side];

                    !known.arrives && known.classes.iter().all(|class| self.sums.is_numbered(*class))
                };
                if sides.into_iter().all(is_number) {
                    changed |= self.joins(Some(sides[0]), Some(sides[1]));
                } else {
                    for side in sides {
                        changed |= !std::mem::replace(&mut self.know(side).pinned, true);
                    }
                }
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
                if let Some(table) = known.table {
                    changed |= self.settle_table(node, table, &program.classes);
                }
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

    /// Has the keys of a table that stays the runtime's own be objects, which the runtime compares, and those of any
    /// other what the class's `==` and `hash()` take. Says whether that changed anything.
    fn settle_table(&mut self, node: Node, table: Table, classes: &[Class]) -> bool {
        let known = self.known[node].clone();
        let mut changed = false;
        if known.pinned || known.leaves || known.arrives {
            if let Some(keys) = known.element {
                let keys = self.know(keys);
                changed |= !(keys.pinned && keys.leaves && keys.arrives);
                (keys.pinned, keys.leaves, keys.arrives) = (true, true, true);
            }
            if let Some(values) = table.value {
                let values = self.know(values);
                changed |= !values.pinned || known.leaves && !values.leaves || known.arrives && !values.arrives;
                values.pinned = true;
                values.leaves |= known.leaves;
                values.arrives |= known.arrives;
            }

            return changed;
        }
        let Some(keys) = known.element else {
            return false;
        };
        if self.are_themselves(keys, classes) {
            return !std::mem::replace(&mut self.know(keys).pinned, true);
        }
        for class in self.know(keys).classes.clone() {
            let Some((equals, hash)) = classes[class].keyed.filter(|_| self.plain_keys[class]) else {
                self.know(node).pinned = true;
                return true;
            };
            for parameter in [self.locals[equals.0][0], self.locals[equals.0][1], self.locals[hash.0][0]] {
                changed |= self.joins(Some(keys), parameter);
            }
        }

        changed
    }

    /// Whether each object of the node is a key of its own, as the case of an enum is: its class has no `==`.
    fn are_themselves(&self, node: Node, classes: &[Class]) -> bool {
        let known = &self.known[self.root(node)];

        !known.arrives && !known.classes.is_empty() && known.classes.iter().all(|class| classes[*class].keyed.is_none())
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
    fn is_nullable(&self, node: Node) -> bool {
        self.known[self.root(node)].nullable
    }

    /// How the fields are held where there may be no object. The number of a case is never 0, so 0 says that by itself.
    fn or_null(&self, flat: Flat) -> Flat {
        if self.sums.is_number(flat.class) { flat } else { flat.or_null() }
    }

    fn class_of(&self, node: Node) -> Option<usize> {
        let known = &self.known[self.root(node)];
        let kept = known.pinned || known.leaves || known.arrives || known.element.is_some();
        let (first, others) = known.classes.split_first()?;
        let class = self.sums.whole(*first);
        if others.iter().any(|other| self.sums.whole(*other) != class) {
            return None;
        }

        (!kept && self.may_be_flat[class]).then_some(class)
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
            if let Some(node) = node
                && let Some(held) = self.class_of(*node)
            {
                let flat = self.flat(classes, held, within)?;
                *kind = Type::Struct(if self.is_nullable(*node) { self.or_null(flat) } else { flat });
            }
        }
        within.pop();
        let flat = Flat { class, fields: Vec::leak(fields), nullable: false };
        let (words, counted) = flat.words();

        if words <= WORDS && counted.count_ones() <= COUNTED { Ok(flat) } else { Err(class) }
    }

    /// How an object of each class is held as its fields, where it can be.
    fn flats(&mut self, classes: &[Class]) -> Vec<Option<Flat>> {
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

        flats
    }

    /// What the entries of the node's table are, where it can be the program's own.
    fn packed(&self, node: Node, flats: &[Option<Flat>], classes: &[Class]) -> Option<Pack> {
        let known = &self.known[node];
        let table = known.table.filter(|_| !(known.pinned || known.leaves || known.arrives))?;
        if table.values == Element::Mixed {
            return None;
        }
        let (key, keyed, leads) = match table.key.unwrap_or(Type::Int) {
            Type::Object if known.element.is_some_and(|keys| self.are_themselves(keys, classes)) => {
                (Type::Object, None, true)
            }
            Type::Object => {
                let element = known.element.filter(|element| !self.is_nullable(*element))?;
                let class = self.class_of(element)?;
                let (equals, hash) = classes[class].keyed?;
                let flat = flats[class]?;

                (Type::Struct(flat), Some((equals.0, hash.0)), flat.leads())
            }
            key => (key, None, false),
        };
        let flat = table.value.filter(|_| table.values == Element::Counted).and_then(|value| {
            let flat = flats[self.class_of(value)?]?;

            Some(if self.is_nullable(value) { self.or_null(flat) } else { flat })
        });
        let value = table.is_map.then(|| flat.map_or(table.values, Element::Flat));
        let leads = leads
            || match value {
                Some(Element::Flat(flat)) => flat.leads(),
                value => value == Some(Element::Counted) && !table.texts,
            };

        Some(Pack { key: Box::leak(Box::new(key)), value, keyed, leads })
    }

    /// Decides how the values of each node are held, and says of each class whether code that is not known gets an
    /// object of it.
    fn decide(&mut self, program: &Program, functions: &[Function]) -> Vec<bool> {
        let classes = &program.classes;
        let (left, flats, packs) = loop {
            let left = self.settle(program, functions);
            let flats = self.flats(classes);
            let tables = (0..self.parents.len()).filter(|&node| self.parents[node] == node);
            let tables: Vec<Node> = tables.filter(|&node| self.known[node].table.is_some()).collect();
            let packs: Vec<_> = tables.iter().map(|&node| (node, self.packed(node, &flats, classes))).collect();
            let mut settled = true;
            for (node, pack) in &packs {
                // What the runtime's own table holds are objects, so the rest is worked out again.
                settled &= pack.is_some() || std::mem::replace(&mut self.known[*node].pinned, true);
                let value = self.known[*node].table.and_then(|table| table.value);
                let costs =
                    |class: usize| flats[class].is_none_or(|flat| flat.words().1.count_ones() > COUNTED_IN_A_TABLE);
                if let Some(value) = value.filter(|&value| self.class_of(value).is_some_and(costs)) {
                    self.know(value).pinned = true;
                    settled = false;
                }
            }
            if settled {
                break (left, flats, packs);
            }
        };
        for node in 0..self.parents.len() {
            if self.parents[node] == node
                && let Some(flat) = self.class_of(node).and_then(|class| flats[class])
            {
                let flat = if self.is_nullable(node) { self.or_null(flat) } else { flat };
                self.decided.insert(node, Type::Struct(flat));
            }
        }
        for node in 0..self.parents.len() {
            if self.parents[node] == node
                && self.known[node].table.is_none()
                && let Some(element) = self.known[node].element
                && let Some(Type::Struct(flat)) = self.decided.get(&self.root(element)).copied()
            {
                self.decided.insert(node, Type::List(Element::Flat(flat)));
            }
        }
        for (node, pack) in packs {
            if let Some(pack) = pack {
                self.decided.insert(node, Type::Packed(pack));
            }
        }

        left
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

impl Table {
    const fn of(values: Element) -> Self {
        Self { key: None, values, is_map: false, texts: false, value: None }
    }
}

/// A new object that is its fields.
fn new_of(flat: Flat, mut values: Vec<(usize, Expression)>) -> Expression {
    if flat.nullable {
        values.push((flat.fields.len() - 1, Expression::Bool(true)));
    }

    Expression::Fields(flat, None, values)
}

/// The runtime's function for a `List` of fields in the place of the one of the symbol, for one of references.
fn renamed(symbol: &str) -> Option<&'static str> {
    LISTS.iter().find(|(of_references, _)| *of_references == symbol).map(|(_, of_fields)| *of_fields)
}

/// Each function that code outside the program's own calls runs on an object of the class.
pub(crate) fn methods_of(class: &Class) -> Vec<usize> {
    let mut found = called_through(class);
    found.extend(class.inherited.iter().map(|(_, method)| method.0));

    found
}

/// The functions that a call finds through the table of the class, but for those it finds by their names.
pub(crate) fn called_through(class: &Class) -> Vec<usize> {
    let mut found: Vec<usize> = class.methods.iter().flatten().map(|method| method.0).collect();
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
