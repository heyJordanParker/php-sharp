//! The classes and members the rows declare. A type hint stays a row until something asks for its type.

use std::collections::hash_map::Entry;

use mago_hash::HashMap;

use mago_syntax::cst::NodeKind;

use crate::Name;
use crate::Tables;
use crate::types::TypeId;

/// A row of one file.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct At {
    pub file: u32,
    pub row: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Method,
    Property,
    Constant,
    Case,
}

pub struct Class {
    pub name: Name,
    pub at: At,
    pub kind: NodeKind,
    pub parameters: Vec<(Name, Option<At>)>,
    /// The hints of the classes and interfaces above it.
    pub above: Vec<At>,
    pub members: HashMap<Name, u32>,
    /// What an extension's methods call the value they are called on.
    pub receiver: Name,
    /// The class an extension is written in, and else the class itself.
    pub outer: u32,
    /// The row of each attribute written on it.
    pub attributes: Vec<At>,
    /// Whether only its namespace and those below reach it.
    pub internal: bool,
}

pub struct Parameter {
    pub name: Name,
    pub hint: Option<At>,
    pub default: bool,
    pub variadic: bool,
    /// Whether plain PHP takes it by reference.
    pub by_reference: bool,
    /// The type it takes, once a call or the body asks.
    pub taken: Option<TypeId>,
}

/// Who reaches what is written `private`, `internal` or neither.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Open,
    Private,
    Internal,
}

pub struct Member {
    pub class: u32,
    pub name: Name,
    pub sort: Sort,
    pub at: At,
    pub is_static: bool,
    pub private: bool,
    pub internal: bool,
    /// Who sets the property, when fewer than read it.
    pub set: Access,
    /// Whether it is an extension's method that changes the value it is called on.
    pub mutates: bool,
    /// Whether `public` or `protected` is written on it.
    pub open: bool,
    pub is_async: bool,
    pub parameters: Box<[Parameter]>,
    /// The hint of its value: what a method returns, or what a property, a constant or an extension's receiver is.
    pub hint: Option<At>,
    pub value: Option<TypeId>,
    /// Whether it stores a value with no accessor, which makes it a field and no property.
    pub field: bool,
    /// Whether it is declared with an effect.
    pub effect: bool,
    /// What few members have, apart from them.
    pub rare: Option<Box<Rare>>,
}

/// What few members have.
#[derive(Default)]
pub struct Rare {
    pub type_parameters: Box<[(Name, Option<At>)]>,
    /// The receiver of an extension's method.
    pub extends: Option<At>,
    /// The row of each attribute written on it.
    pub attributes: Vec<At>,
}

impl Member {
    #[must_use]
    pub fn type_parameters(&self) -> &[(Name, Option<At>)] {
        self.rare.as_ref().map_or(&[], |rare| &rare.type_parameters)
    }

    #[must_use]
    pub fn extends(&self) -> Option<At> {
        self.rare.as_ref().and_then(|rare| rare.extends)
    }

    #[must_use]
    pub fn attributes(&self) -> &[At] {
        self.rare.as_ref().map_or(&[], |rare| &rare.attributes)
    }

    pub fn rare_mut(&mut self) -> &mut Rare {
        self.rare.get_or_insert_default()
    }
}

#[derive(Default)]
pub struct Declarations {
    pub classes: Vec<Class>,
    pub members: Vec<Member>,
    /// The method and the named constructor of one class that take one name, by the later one's row.
    pub clashes: Vec<At>,
    /// The row of each effect the `uses` of a member lists, for those that list one.
    pub uses: HashMap<u32, Box<[At]>>,
    pub by_name: HashMap<Name, u32>,
    /// PHP's functions, as the prelude declares them.
    pub functions: HashMap<Name, u32>,
    /// The laws of each class, which only a law's body calls.
    pub laws: HashMap<(u32, Name), u32>,
    /// The first member each row declares.
    pub by_row: HashMap<(u32, u32), u32>,
    /// The namespace each file declares.
    pub namespaces: HashMap<u32, Name>,
    /// What each file's short names are imported as.
    pub imports: HashMap<(u32, Name), Name>,
    /// Each import's row, with the name it imports.
    pub imported: Vec<(At, Name)>,
    /// The methods of extensions, by their name.
    pub extensions: HashMap<Name, Vec<u32>>,
    /// Each declaration of a name that one before it declares, which keeps the name.
    pub repeated: Vec<At>,
}

/// The children of the row `of` in its file.
pub fn children(tables: &Tables, of: At) -> impl Iterator<Item = At> + '_ {
    let rows = &tables.files[of.file as usize];
    let end = rows[of.row as usize].end;
    let mut next = of.row + 1;

    std::iter::from_fn(move || {
        (next < end).then(|| {
            let row = next;
            next = rows[row as usize].end;

            At { file: of.file, row }
        })
    })
}

#[must_use]
pub fn kind(tables: &Tables, at: At) -> NodeKind {
    tables.files[at.file as usize][at.row as usize].kind
}

#[must_use]
pub fn name(tables: &Tables, at: At) -> Name {
    tables.files[at.file as usize][at.row as usize].name
}

#[must_use]
pub fn child(tables: &Tables, of: At, wanted: NodeKind) -> Option<At> {
    children(tables, of).find(|&one| kind(tables, one) == wanted)
}

impl Declarations {
    pub fn collect(tables: &mut Tables) -> Declarations {
        let mut declarations = Declarations::default();
        // The first class holds what no class does: the functions.
        declarations.classes.push(Class {
            internal: false,
            name: 0,
            at: At::default(),
            kind: NodeKind::Program,
            parameters: Vec::new(),
            above: Vec::new(),
            members: HashMap::default(),
            receiver: 0,
            outer: 0,
            attributes: Vec::new(),
        });
        for file in 0..tables.files.len() as u32 {
            declarations.walk(tables, At { file, row: 0 }, 0);
        }

        declarations
    }

    fn walk(&mut self, tables: &mut Tables, at: At, namespace: Name) {
        let mut namespace = namespace;
        let found: Vec<At> = children(tables, at).collect();
        for one in found {
            match kind(tables, one) {
                NodeKind::Identifier => {
                    namespace = name(tables, one);
                    self.namespaces.insert(one.file, namespace);
                }
                NodeKind::Class | NodeKind::Interface | NodeKind::Struct | NodeKind::Enum | NodeKind::Event => {
                    self.class(tables, one, namespace)
                }
                NodeKind::Namespace | NodeKind::NamespaceBody | NodeKind::NamespaceImplicitBody => {
                    self.walk(tables, one, namespace);
                }
                NodeKind::Use => self.import(tables, one),
                NodeKind::Function if namespace == 0 || tables.plain(one.file) => {
                    let member = self.method(tables, one, 0);
                    let mut called = self.members[member as usize].name;
                    if namespace != 0 {
                        let full = [tables.names.text(namespace), b"\\", tables.names.text(called)].concat();
                        called = tables.names.intern(&full);
                    }
                    self.functions.entry(called).or_insert(member);
                }
                _ => {}
            }
        }
    }

    fn import(&mut self, tables: &mut Tables, at: At) {
        let end = tables.files[at.file as usize][at.row as usize].end;
        for row in at.row + 1..end {
            let item = At { file: at.file, row };
            if kind(tables, item) != NodeKind::UseItem {
                continue;
            }
            let Some(full) = child(tables, item, NodeKind::Identifier).map(|one| name(tables, one)) else {
                continue;
            };
            let alias = child(tables, item, NodeKind::UseItemAlias)
                .and_then(|one| child(tables, one, NodeKind::LocalIdentifier));
            let short = match alias {
                Some(alias) => name(tables, alias),
                None => {
                    let text = tables.names.text(full);
                    let part = text.rsplit(|&byte| byte == b'\\').next().unwrap_or(text).to_vec();
                    tables.names.intern(&part)
                }
            };
            self.imports.insert((at.file, short), full);
            self.imported.push((item, full));
        }
    }

    fn class(&mut self, tables: &mut Tables, at: At, namespace: Name) {
        let number = self.classes.len() as u32;
        let what = kind(tables, at);
        self.classes.push(Class {
            name: 0,
            at,
            kind: what,
            parameters: Vec::new(),
            above: Vec::new(),
            members: HashMap::default(),
            receiver: 0,
            outer: number,
            attributes: Vec::new(),
            internal: false,
        });
        let short = child(tables, at, NodeKind::LocalIdentifier).map_or(0, |one| name(tables, one));
        let full = match namespace {
            0 => short,
            _ => {
                let full = [tables.names.text(namespace), b"\\", tables.names.text(short)].concat();
                tables.names.intern(&full)
            }
        };
        let mut class = Class {
            name: full,
            at,
            kind: what,
            parameters: Vec::new(),
            above: Vec::new(),
            members: HashMap::default(),
            receiver: 0,
            outer: number,
            attributes: Vec::new(),
            internal: what != NodeKind::Extension && !tables.plain(at.file) && !modified(tables, at, b"public"),
        };
        let receiver = child(tables, at, NodeKind::FunctionLikeParameterList)
            .and_then(|list| child(tables, list, NodeKind::FunctionLikeParameter))
            .and_then(|one| child(tables, one, NodeKind::Hint))
            // An extension that adds only static members names its type alone.
            .or_else(|| child(tables, at, NodeKind::Hint).filter(|_| what == NodeKind::Extension));
        class.receiver = child(tables, at, NodeKind::FunctionLikeParameterList)
            .and_then(|list| child(tables, list, NodeKind::FunctionLikeParameter))
            .and_then(|one| child(tables, one, NodeKind::DirectVariable))
            .map_or(0, |one| name(tables, one));
        let parts: Vec<At> = children(tables, at).collect();
        for part in parts {
            match kind(tables, part) {
                NodeKind::FunctionLikeParameterList if what == NodeKind::Event => {
                    self.event(tables, part, number, short, &mut class);
                }
                NodeKind::TypeParameterList => class.parameters = type_parameters(tables, part),
                NodeKind::AttributeList => class.attributes.extend(children(tables, part)),
                NodeKind::Extension => {
                    let inner = self.classes.len();
                    self.class(tables, part, namespace);
                    self.classes[inner].outer = number;
                }
                NodeKind::Inheritance | NodeKind::Extends | NodeKind::Implements => {
                    class.above.extend(children(tables, part));
                }
                NodeKind::Law => {
                    let member = self.method(tables, part, number);
                    let called = self.members[member as usize].name;
                    self.laws.insert((number, called), member);
                }
                NodeKind::Method | NodeKind::Operator | NodeKind::NamedConstructor => {
                    let member = self.method(tables, part, number);
                    let called = self.members[member as usize].name;
                    if what == NodeKind::Extension {
                        if receiver.is_some() {
                            self.members[member as usize].rare_mut().extends = receiver;
                        }
                        self.members[member as usize].mutates = child(tables, at, NodeKind::FunctionLikeParameterList)
                            .and_then(|list| child(tables, list, NodeKind::FunctionLikeParameter))
                            .is_some_and(|one| modified(tables, one, b"ref"));
                        self.extensions.entry(called).or_default().push(member);
                    } else if let Some(taken) = class.members.insert(called, member) {
                        let named =
                            |one: u32| kind(tables, self.members[one as usize].at) == NodeKind::NamedConstructor;
                        if named(taken) != named(member) {
                            self.clashes.push(self.members[member as usize].at);
                        }
                    }
                    let promoted: Vec<u32> = self.promoted(tables, part, number);
                    for property in promoted {
                        class.members.insert(self.members[property as usize].name, property);
                    }
                }
                NodeKind::Property | NodeKind::ClassLikeConstant | NodeKind::EnumCase | NodeKind::Indexer => {
                    for member in self.values(tables, part, number) {
                        class.members.insert(self.members[member as usize].name, member);
                    }
                }
                _ => {}
            }
        }

        if what == NodeKind::Extension {
            self.classes[number as usize] = class;
            return;
        }
        // Every enum's cases have these, the value only where the enum is backed by one, and a backed struct the value.
        let backing = child(tables, at, NodeKind::EnumBackingTypeHint);
        if what == NodeKind::Enum || (what == NodeKind::Struct && backing.is_some()) {
            let written = backing.and_then(|one| child(tables, one, NodeKind::Hint));
            for (called, hint) in [("name", None), ("value", written)] {
                if called == "name" && what == NodeKind::Struct {
                    continue;
                }
                let called = tables.names.intern(called.as_bytes());
                let mut member = Self::blank(number, called, Sort::Property, at);
                member.hint = hint;
                let member = self.add(member);
                class.members.insert(called, member);
            }
        }
        match self.by_name.entry(full) {
            Entry::Occupied(_) => self.repeated.push(at),
            Entry::Vacant(free) => {
                free.insert(number);
            }
        }
        self.classes[number as usize] = class;
        if what == NodeKind::Enum && child(tables, at, NodeKind::Keyword).is_some() {
            self.case_classes(tables, number);
        }
    }

    /// Declares each case of the machine `machine` as the class it runs as, spec section 20.2: a class of the machine,
    /// which holds the case's data and the members of its block.
    fn case_classes(&mut self, tables: &mut Tables, machine: u32) {
        let (at, full, internal) = {
            let class = &self.classes[machine as usize];

            (class.at, class.name, class.internal)
        };
        let Some(named) = child(tables, at, NodeKind::LocalIdentifier) else {
            return;
        };
        let cases: Vec<At> = children(tables, at).filter(|&one| kind(tables, one) == NodeKind::EnumCase).collect();
        for case in cases {
            let parts: Vec<At> = children(tables, case).collect();
            let Some(item) = parts.iter().find_map(|&one| {
                child(tables, one, NodeKind::EnumCaseDataItem).or_else(|| {
                    child(tables, one, NodeKind::EnumCaseUnitItem)
                        .or_else(|| child(tables, one, NodeKind::EnumCaseBackedItem))
                })
            }) else {
                continue;
            };
            let Some(short) = child(tables, item, NodeKind::LocalIdentifier).map(|one| name(tables, one)) else {
                continue;
            };
            let full = [tables.names.text(full), b"\\", tables.names.text(short)].concat();
            let full = tables.names.intern(&full);
            let number = self.classes.len() as u32;
            let mut members = HashMap::default();
            if let Some(list) = child(tables, item, NodeKind::FunctionLikeParameterList) {
                let fields: Vec<At> = children(tables, list).collect();
                for one in fields {
                    let called = variable(tables, one);
                    let mut member = Self::blank(number, called, Sort::Property, one);
                    member.hint = child(tables, one, NodeKind::Hint);
                    member.set = Access::Private;
                    members.insert(called, self.add(member));
                }
            }
            self.classes.push(Class {
                name: full,
                at: case,
                kind: NodeKind::EnumCase,
                parameters: Vec::new(),
                above: vec![named],
                members: HashMap::default(),
                receiver: 0,
                // What a case's block names, the machine names.
                outer: machine,
                attributes: Vec::new(),
                internal,
            });
            for part in parts {
                if kind(tables, part) == NodeKind::Method {
                    let member = self.method(tables, part, number);
                    members.insert(self.members[member as usize].name, member);
                }
            }
            self.classes[number as usize].members = members;
            self.by_name.entry(full).or_insert(number);
        }
    }

    fn add(&mut self, member: Member) -> u32 {
        let number = self.members.len() as u32;
        self.by_row.entry((member.at.file, member.at.row)).or_insert(number);
        self.members.push(member);

        number
    }

    fn blank(class: u32, name: Name, sort: Sort, at: At) -> Member {
        Member {
            class,
            name,
            sort,
            at,
            is_static: false,
            private: false,
            internal: false,
            set: Access::Open,
            mutates: false,
            open: false,
            effect: false,
            is_async: false,
            parameters: Box::default(),
            hint: None,
            value: None,
            rare: None,
            field: false,
        }
    }

    fn method(&mut self, tables: &mut Tables, at: At, class: u32) -> u32 {
        let mut member = Self::blank(class, 0, Sort::Method, at);
        // A named constructor is called on the class, and its name follows the class's.
        member.is_static = kind(tables, at) == NodeKind::NamedConstructor;
        let parts: Vec<At> = children(tables, at).collect();
        for part in parts {
            match kind(tables, part) {
                NodeKind::Modifier => modifier(tables, part, &mut member),
                NodeKind::LocalIdentifier | NodeKind::BinaryOperator => member.name = name(tables, part),
                NodeKind::AttributeList => member.rare_mut().attributes.extend(children(tables, part)),
                // Statements PHP# does not have end what a member is read from.
                NodeKind::Block => break,
                NodeKind::TypeParameterList => member.rare_mut().type_parameters = type_parameters(tables, part).into(),
                NodeKind::FunctionLikeReturnTypeHint => member.hint = child(tables, part, NodeKind::Hint),
                NodeKind::FunctionLikeParameterList => member.parameters = parameters(tables, part),
                _ => {}
            }
        }
        // Each method of an effect's object is that effect, and a method without a body has the ones its `uses` lists.
        let of_effect = !member.is_static
            && self.classes.get(class as usize).is_some_and(|one| class != 0 && modified(tables, one.at, b"effect"));
        let mut uses = Vec::new();
        if let Some(written) = child(tables, at, NodeKind::Uses) {
            for one in children(tables, written) {
                if tables.names.text(name(tables, one)) != b"none" {
                    uses.push(one);
                }
            }
        }
        member.effect = of_effect || !uses.is_empty();
        let interface = tables.files[at.file as usize].len() > at.row as usize
            && self.classes.get(class as usize).is_some_and(|one| one.kind == NodeKind::Interface);
        if class != 0 && !interface {
            member.private |= unwritten(tables, at);
        }

        let added = self.add(member);
        if !uses.is_empty() {
            self.uses.insert(added, uses.into_boxed_slice());
        }

        added
    }

    /// The constructor and the properties an event's parameters declare, each set once, by `new`.
    fn event(&mut self, tables: &mut Tables, list: At, number: u32, short: Name, class: &mut Class) {
        let mut constructor = Self::blank(number, short, Sort::Method, class.at);
        constructor.parameters = parameters(tables, list);
        class.members.insert(short, self.add(constructor));
        let all: Vec<At> = children(tables, list).collect();
        for one in all {
            let mut member = Self::blank(number, variable(tables, one), Sort::Property, one);
            member.hint = child(tables, one, NodeKind::Hint);
            member.set = Access::Private;
            class.members.insert(member.name, self.add(member));
        }
    }

    /// The properties a constructor's parameters declare.
    fn promoted(&mut self, tables: &mut Tables, at: At, class: u32) -> Vec<u32> {
        let mut found = Vec::new();
        let mut declared = Vec::new();
        let Some(list) = child(tables, at, NodeKind::FunctionLikeParameterList) else {
            return declared;
        };
        let all: Vec<At> = children(tables, list).collect();
        for one in all {
            if child(tables, one, NodeKind::Modifier).is_none() {
                continue;
            }
            let called = variable(tables, one);
            let mut member = Self::blank(class, called, Sort::Property, one);
            member.hint = child(tables, one, NodeKind::Hint);
            for part in children(tables, one) {
                if kind(tables, part) == NodeKind::Modifier {
                    modifier(tables, part, &mut member);
                }
            }
            member.private |= unwritten(tables, one);
            found.push(member);
        }

        for member in found {
            declared.push(self.add(member));
        }

        declared
    }

    /// The members a property, a constant, a case or an indexer declares.
    fn values(&mut self, tables: &mut Tables, at: At, class: u32) -> Vec<u32> {
        let what = kind(tables, at);
        let sort = match what {
            NodeKind::ClassLikeConstant => Sort::Constant,
            NodeKind::EnumCase => Sort::Case,
            _ => Sort::Property,
        };
        let mut shared = Self::blank(class, 0, sort, at);
        let mut named = Vec::new();
        let mut data = None;
        let end = tables.files[at.file as usize][at.row as usize].end;
        let mut row = at.row + 1;
        while row < end {
            let one = At { file: at.file, row };
            row += 1;
            match kind(tables, one) {
                // What follows is the members of a machine's case.
                NodeKind::Method => break,
                NodeKind::Modifier => modifier(tables, one, &mut shared),
                NodeKind::PlainProperty => shared.field = true,
                NodeKind::Attribute => {
                    shared.rare_mut().attributes.push(one);
                    row = tables.files[one.file as usize][one.row as usize].end;
                }
                NodeKind::Hint => {
                    shared.hint = shared.hint.or(Some(one));
                    row = tables.files[one.file as usize][one.row as usize].end;
                }
                NodeKind::ClassLikeConstantItem
                | NodeKind::EnumCaseUnitItem
                | NodeKind::EnumCaseBackedItem
                | NodeKind::EnumCaseDataItem => {
                    if let Some(called) = child(tables, one, NodeKind::LocalIdentifier) {
                        named.push(name(tables, called));
                    }
                    data = child(tables, one, NodeKind::FunctionLikeParameterList);
                    row = tables.files[one.file as usize][one.row as usize].end;
                }
                NodeKind::DirectVariable => {
                    let text = tables.names.text(name(tables, one));
                    let bare = text.strip_prefix(b"$").unwrap_or(text).to_vec();
                    named.push(tables.names.intern(&bare));
                }
                NodeKind::PropertyHookList => {
                    shared.set = set_access(tables, one);
                    break;
                }
                NodeKind::PropertyHookConcreteExpressionBody | NodeKind::FunctionLikeParameterList => break,
                _ => {}
            }
        }
        if what == NodeKind::Indexer {
            named = vec![tables.names.intern(b"this")];
        }

        named
            .into_iter()
            .map(|called| {
                let mut member = Self::blank(class, called, sort, at);
                member.hint = shared.hint;
                // An interface's members are public.
                let interface = self.classes.get(class as usize).is_some_and(|one| one.kind == NodeKind::Interface);
                let unwritten =
                    !tables.plain(at.file) && !interface && sort != Sort::Case && !shared.internal && !shared.open;
                member.private = shared.private || unwritten;
                member.internal = shared.internal;
                member.set = shared.set;
                if !shared.attributes().is_empty() {
                    member.rare_mut().attributes = shared.attributes().to_vec();
                }
                member.field = shared.field;
                member.is_static = shared.is_static || sort != Sort::Property;
                if let Some(list) = data {
                    member.parameters = parameters(tables, list);
                }
                self.add(member)
            })
            .collect()
    }
}

/// Whether a modifier of the row `of` is `word`.
fn modified(tables: &Tables, of: At, word: &[u8]) -> bool {
    children(tables, of)
        .any(|one| kind(tables, one) == NodeKind::Modifier && tables.names.text(name(tables, one)) == word)
}

/// Whether the member at `of` is written with no access modifier, which makes it `private`.
fn unwritten(tables: &Tables, of: At) -> bool {
    let words: [&[u8]; 4] = [b"public", b"protected", b"internal", b"private"];

    // A plain class writes no modifier on what is public.
    !tables.plain(of.file) && !words.iter().any(|word| modified(tables, of, word))
}

/// Who the hooks of `list` let set their property.
fn set_access(tables: &Tables, list: At) -> Access {
    for hook in children(tables, list) {
        let writes = child(tables, hook, NodeKind::LocalIdentifier)
            .is_some_and(|one| matches!(tables.names.text(name(tables, one)), b"set" | b"init"));
        if writes && modified(tables, hook, b"private") {
            return Access::Private;
        }
        if writes && modified(tables, hook, b"internal") {
            return Access::Internal;
        }
    }

    Access::Open
}

/// The name of the variable `of` declares, without the `$` PHP writes and PHP# does not.
fn variable(tables: &mut Tables, of: At) -> Name {
    let Some(called) = child(tables, of, NodeKind::DirectVariable).map(|one| name(tables, one)) else {
        return 0;
    };
    match tables.names.text(called).strip_prefix(b"$") {
        Some(rest) => {
            let rest = rest.to_vec();
            tables.names.intern(&rest)
        }
        None => called,
    }
}

fn parameters(tables: &mut Tables, list: At) -> Box<[Parameter]> {
    let mut all = Vec::new();
    let mut rows = Vec::new();
    rows.extend(children(tables, list));
    for one in rows {
        all.push(Parameter {
            name: variable(tables, one),
            hint: child(tables, one, NodeKind::Hint),
            default: child(tables, one, NodeKind::FunctionLikeParameterDefaultValue).is_some(),
            variadic: name(tables, one) != 0,
            by_reference: false,
            taken: None,
        });
    }

    all.into()
}

fn modifier(tables: &Tables, at: At, member: &mut Member) {
    match tables.names.text(name(tables, at)) {
        b"static" => member.is_static = true,
        b"private" => member.private = true,
        b"internal" => member.internal = true,
        b"public" | b"protected" => member.open = true,
        b"async" => member.is_async = true,
        _ => {}
    }
}

fn type_parameters(tables: &Tables, list: At) -> Vec<(Name, Option<At>)> {
    children(tables, list)
        .map(|one| {
            let called = child(tables, one, NodeKind::LocalIdentifier).map_or(0, |v| name(tables, v));
            let bound = child(tables, one, NodeKind::TypeParameterBound).and_then(|b| child(tables, b, NodeKind::Hint));

            (called, bound)
        })
        .collect()
}
