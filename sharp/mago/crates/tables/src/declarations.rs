//! The classes and members the rows declare. A type hint stays a row until something asks for its type.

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
}

pub struct Parameter {
    pub name: Name,
    pub hint: Option<At>,
    pub default: bool,
    pub variadic: bool,
}

pub struct Member {
    pub class: u32,
    pub name: Name,
    pub sort: Sort,
    pub at: At,
    pub is_static: bool,
    pub private: bool,
    pub is_async: bool,
    pub parameters: Vec<Parameter>,
    pub type_parameters: Vec<(Name, Option<At>)>,
    /// The hint of its value: what a method returns, or what a property, a constant or an extension's receiver is.
    pub hint: Option<At>,
    /// The receiver of an extension's method.
    pub extends: Option<At>,
    pub value: Option<TypeId>,
    pub taken: Vec<Option<TypeId>>,
    /// The row of each attribute written on it.
    pub attributes: Vec<At>,
    /// Whether it stores a value with no accessor, which makes it a field and no property.
    pub field: bool,
}

#[derive(Default)]
pub struct Declarations {
    pub classes: Vec<Class>,
    pub members: Vec<Member>,
    pub by_name: HashMap<Name, u32>,
    /// PHP's functions, as the prelude declares them.
    pub functions: HashMap<Name, u32>,
    /// The first member each row declares.
    pub by_row: HashMap<(u32, u32), u32>,
    /// The namespace each file declares.
    pub namespaces: HashMap<u32, Name>,
    /// What each file's short names are imported as.
    pub imports: HashMap<(u32, Name), Name>,
    /// The methods of extensions, by their name.
    pub extensions: HashMap<Name, Vec<u32>>,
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
                NodeKind::Class | NodeKind::Interface | NodeKind::Struct | NodeKind::Enum => {
                    self.class(tables, one, namespace)
                }
                NodeKind::Namespace | NodeKind::NamespaceBody | NodeKind::NamespaceImplicitBody => {
                    self.walk(tables, one, namespace);
                }
                NodeKind::Use => self.import(tables, one),
                NodeKind::Function if namespace == 0 => {
                    let member = self.method(tables, one, 0);
                    self.functions.entry(self.members[member as usize].name).or_insert(member);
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
        };
        let receiver = child(tables, at, NodeKind::FunctionLikeParameterList)
            .and_then(|list| child(tables, list, NodeKind::FunctionLikeParameter))
            .and_then(|one| child(tables, one, NodeKind::Hint));
        class.receiver = child(tables, at, NodeKind::FunctionLikeParameterList)
            .and_then(|list| child(tables, list, NodeKind::FunctionLikeParameter))
            .and_then(|one| child(tables, one, NodeKind::DirectVariable))
            .map_or(0, |one| name(tables, one));
        let parts: Vec<At> = children(tables, at).collect();
        for part in parts {
            match kind(tables, part) {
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
                NodeKind::Method | NodeKind::Operator => {
                    let member = self.method(tables, part, number);
                    let called = self.members[member as usize].name;
                    if what == NodeKind::Extension {
                        self.members[member as usize].extends = receiver;
                        self.extensions.entry(called).or_default().push(member);
                    } else {
                        class.members.insert(called, member);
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
        self.by_name.insert(full, number);
        self.classes[number as usize] = class;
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
            is_async: false,
            parameters: Vec::new(),
            type_parameters: Vec::new(),
            hint: None,
            extends: None,
            value: None,
            taken: Vec::new(),
            attributes: Vec::new(),
            field: false,
        }
    }

    fn method(&mut self, tables: &mut Tables, at: At, class: u32) -> u32 {
        let mut member = Self::blank(class, 0, Sort::Method, at);
        let parts: Vec<At> = children(tables, at).collect();
        for part in parts {
            match kind(tables, part) {
                NodeKind::Modifier => modifier(tables, part, &mut member),
                NodeKind::LocalIdentifier | NodeKind::BinaryOperator => member.name = name(tables, part),
                NodeKind::AttributeList => member.attributes.extend(children(tables, part)),
                // Statements PHP# does not have end what a member is read from.
                NodeKind::Block => break,
                NodeKind::TypeParameterList => member.type_parameters = type_parameters(tables, part),
                NodeKind::FunctionLikeReturnTypeHint => member.hint = child(tables, part, NodeKind::Hint),
                NodeKind::FunctionLikeParameterList => member.parameters = parameters(tables, part),
                _ => {}
            }
        }
        member.taken = vec![None; member.parameters.len()];

        self.add(member)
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
                NodeKind::Modifier => modifier(tables, one, &mut shared),
                NodeKind::PlainProperty => shared.field = true,
                NodeKind::Attribute => {
                    shared.attributes.push(one);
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
                NodeKind::PropertyHookList
                | NodeKind::PropertyHookConcreteExpressionBody
                | NodeKind::FunctionLikeParameterList => break,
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
                member.private = shared.private;
                member.attributes.clone_from(&shared.attributes);
                member.field = shared.field;
                member.is_static = shared.is_static || sort != Sort::Property;
                if let Some(list) = data {
                    member.parameters = parameters(tables, list);
                    member.taken = vec![None; member.parameters.len()];
                }
                self.add(member)
            })
            .collect()
    }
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

fn parameters(tables: &mut Tables, list: At) -> Vec<Parameter> {
    let mut all = Vec::new();
    let mut rows = Vec::new();
    rows.extend(children(tables, list));
    for one in rows {
        all.push(Parameter {
            name: variable(tables, one),
            hint: child(tables, one, NodeKind::Hint),
            default: child(tables, one, NodeKind::FunctionLikeParameterDefaultValue).is_some(),
            variadic: name(tables, one) != 0,
        });
    }

    all
}

fn modifier(tables: &Tables, at: At, member: &mut Member) {
    match tables.names.text(name(tables, at)) {
        b"static" => member.is_static = true,
        b"private" => member.private = true,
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
