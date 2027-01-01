//! What the program takes from outside its own rows: the classes and functions of the prelude, read as today's check
//! reads them, docblock types included. Each is taken the first time something names it.

use mago_codex::metadata::function_like::FunctionLikeMetadata;
use mago_codex::symbol::SymbolKind;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::array::TArray;
use mago_codex::ttype::atomic::array::key::ArrayKey;
use mago_codex::ttype::atomic::callable::TCallable;
use mago_codex::ttype::atomic::object::TObject;
use mago_codex::ttype::atomic::reference::TReference;
use mago_codex::ttype::atomic::scalar::TScalar;
use mago_codex::ttype::atomic::scalar::class_like_string::TClassLikeString;
use mago_codex::ttype::union::TUnion;
use mago_codex::visibility::Visibility;
use mago_hash::HashMap;
use mago_syntax::cst::NodeKind;
use mago_word::Word;
use mago_word::word;

use super::Checker;
use super::Given;
use crate::Name;
use crate::declarations::Access;
use crate::declarations::At;
use crate::declarations::Class;
use crate::declarations::Member;
use crate::declarations::Parameter;
use crate::declarations::Rare;
use crate::declarations::Sort;
use crate::types::ANY;
use crate::types::BOOL;
use crate::types::FALSE;
use crate::types::FLOAT;
use crate::types::INT;
use crate::types::MIXED;
use crate::types::NEVER;
use crate::types::NULL;
use crate::types::OBJECT;
use crate::types::Shape;
use crate::types::TEXT;
use crate::types::TRUE;
use crate::types::TypeId;
use crate::types::VOID;

/// Where the type parameters a type names are declared.
#[derive(Clone, Copy)]
pub(super) struct Scope {
    pub(super) class: u32,
    pub(super) member: u32,
}

/// A row no file holds.
const OUTSIDE: At = At { file: u32::MAX, row: 0 };

impl Checker<'_> {
    /// The number of the prelude's class `full`, taking it in the first time.
    pub(super) fn outside_class(&mut self, full: Name) -> Option<u32> {
        let written = word(self.tables.names.text(full));
        if self.prelude.get_class_like(written).is_none() {
            self.load(written.as_bytes());
        }
        let found = self.prelude.get_class_like(written)?;
        let called = self.tables.names.intern(found.original_name.as_bytes());
        if let Some(&class) = self.declarations.by_name.get(&called) {
            return Some(class);
        }
        let number = self.declarations.classes.len() as u32;
        let parameters =
            found.template_types.keys().map(|one| (self.tables.names.intern(one.as_bytes()), None)).collect();
        self.declarations.classes.push(Class {
            attributes: Vec::new(),
            internal: false,
            name: called,
            at: OUTSIDE,
            kind: match found.kind {
                SymbolKind::Enum => NodeKind::Enum,
                SymbolKind::Interface => NodeKind::Interface,
                _ => NodeKind::Class,
            },
            parameters,
            above: Vec::new(),
            members: HashMap::default(),
            receiver: 0,
            outer: number,
        });
        self.declarations.by_name.insert(called, number);
        self.declarations.by_name.insert(full, number);
        self.outside.insert(number, found.name);

        Some(number)
    }

    /// Whether the prelude's class `class` is, or has above it, one of the class `of`.
    pub(super) fn outside_is(&self, class: u32, of: u32) -> bool {
        let Some(&wanted) = self.outside.get(&of) else {
            return false;
        };
        let prelude = &self.prelude;
        let Some(found) = self.outside.get(&class).and_then(|&one| prelude.get_class_like(one)) else {
            return false;
        };

        found.all_parent_classes.contains(&wanted) || found.all_parent_interfaces.contains(&wanted)
    }

    /// Whether the prelude's class `class` can be thrown.
    pub(super) fn outside_throws(&self, class: u32) -> bool {
        self.outside
            .get(&class)
            .and_then(|&one| self.prelude.get_class_like(one))
            .is_some_and(|one| one.name == word("throwable") || one.all_parent_interfaces.contains(&word("throwable")))
    }

    /// Whether the prelude's class `class` is written `abstract`.
    pub(super) fn outside_abstract(&self, class: u32) -> bool {
        self.outside
            .get(&class)
            .and_then(|&one| self.prelude.get_class_like(one))
            .is_some_and(|one| one.flags.is_abstract())
    }

    /// Whether the prelude's class `class` is written `final`, is `readonly`, or is an `enum`.
    pub(super) fn outside_declared(&self, class: u32) -> [bool; 3] {
        let found = self.outside.get(&class).and_then(|&one| self.prelude.get_class_like(one));

        found.map_or([false; 3], |one| [one.flags.is_final(), one.flags.is_readonly(), one.kind.is_enum()])
    }

    /// Whether the prelude's class `class` is a trait.
    pub(super) fn outside_trait(&self, class: u32) -> bool {
        let found = self.outside.get(&class).and_then(|&one| self.prelude.get_class_like(one));

        found.is_some_and(|one| one.kind.is_trait())
    }

    /// The bits of the `Attribute` flags of the prelude's class `class`, when it is an attribute class.
    pub(super) fn outside_attribute_flags(&self, class: u32) -> Option<u16> {
        let found = self.outside.get(&class).and_then(|&one| self.prelude.get_class_like(one))?;

        found.attribute_flags.map(|flags| flags.bits() as u16)
    }

    /// Whether the prelude's class can be looped over.
    pub(super) fn outside_iterates(&self, class: u32) -> bool {
        self.outside
            .get(&class)
            .and_then(|&one| self.prelude.get_class_like(one))
            .is_some_and(|one| one.all_parent_interfaces.contains(&word("traversable")))
    }

    /// The method `called` of the prelude's class `class`, inherited ones too.
    fn outside_method(&self, class: u32, called: Name) -> Option<&FunctionLikeMetadata> {
        let owner = *self.outside.get(&class)?;

        self.prelude.get_declaring_method(owner, word(self.tables.names.text(called)))
    }

    /// Whether the plain PHP member `member` is written `final`.
    pub(super) fn outside_closed(&self, member: u32) -> bool {
        let declared = &self.declarations.members[member as usize];
        let Some(owner) = self.outside.get(&declared.class).and_then(|&one| self.prelude.get_class_like(one)) else {
            return false;
        };
        let called = word(self.tables.names.text(declared.name));
        match declared.sort {
            Sort::Method => self
                .outside_method(declared.class, declared.name)
                .and_then(|method| method.method_metadata.as_ref())
                .is_some_and(|method| method.is_final),
            Sort::Constant => owner.constants.get(&called).is_some_and(|constant| constant.flags.is_final()),
            _ => false,
        }
    }

    /// Whether the plain PHP member `member` is written `protected`.
    pub(super) fn outside_protected(&self, member: u32) -> bool {
        let declared = &self.declarations.members[member as usize];
        if declared.sort == Sort::Property {
            let variable = word([b"$", self.tables.names.text(declared.name)].concat());
            let owner = self.outside.get(&declared.class);

            return owner
                .and_then(|&one| self.prelude.get_declaring_property(one, variable))
                .is_some_and(|property| property.read_visibility == Visibility::Protected);
        }

        declared.sort == Sort::Method
            && self
                .outside_method(declared.class, declared.name)
                .and_then(|method| method.method_metadata.as_ref())
                .is_some_and(|method| method.visibility == Visibility::Protected)
    }

    /// Whether the prelude's class `class` has a body for the method `called`.
    pub(super) fn outside_concrete(&self, class: u32, called: Name) -> bool {
        self.declarations.classes[class as usize].kind != NodeKind::Interface
            && self
                .outside_method(class, called)
                .and_then(|method| method.method_metadata.as_ref())
                .is_some_and(|method| !method.is_abstract)
    }

    /// The methods the prelude's class `class` leaves with no body.
    pub(super) fn outside_owed(&mut self, class: u32) -> Vec<Name> {
        let Some(found) = self.outside.get(&class).and_then(|&one| self.prelude.get_class_like(one)) else {
            return Vec::new();
        };
        let interface = self.declarations.classes[class as usize].kind == NodeKind::Interface;
        let names = &mut self.tables.names;

        found
            .declaring_method_ids
            .keys()
            .filter_map(|&name| self.prelude.get_declaring_method(found.name, name))
            .filter(|method| interface || method.method_metadata.as_ref().is_some_and(|method| method.is_abstract))
            .map(|method| names.intern(method.original_name.as_bytes()))
            .collect()
    }

    /// Whether the prelude's class answers members it does not declare.
    pub(super) fn outside_is_open(&self, class: u32) -> bool {
        self.outside.get(&class).is_some_and(|&one| {
            self.prelude.get_declaring_method(one, word("__call")).is_some()
                || self.prelude.get_declaring_method(one, word("__get")).is_some()
        })
    }

    /// The member `called` of the prelude's class `class`, inherited ones too.
    pub(super) fn outside_member(&mut self, class: u32, called: Name) -> Option<u32> {
        let owner = *self.outside.get(&class)?;
        let text = self.tables.names.text(called).to_vec();
        let written = word(&text);
        let method = self.prelude.get_declaring_method(owner, written).cloned();
        let member = if let Some(method) = method {
            let number = self.outside_function(&method, class);
            self.declarations.members[number as usize].name = called;
            // A line states the signature of the method the class that declares it has.
            if let Some(declaring) = self.prelude.get_declaring_method_class(owner, written) {
                self.state(number, class, declaring.as_bytes(), &text);
                self.plain_member(number, declaring.as_bytes(), &text);
            }

            number
        } else {
            let prelude = &self.prelude;
            let found = prelude.get_class_like(owner)?;
            let variable = word([b"$".as_slice(), &text].concat());
            let declaring = found.declaring_property_ids.get(&variable).and_then(|&one| prelude.get_class_like(one));
            let owner_of = declaring.map(|one| one.name);
            let (sort, value, is_static, private) =
                if let Some(property) = declaring.and_then(|one| one.properties.get(&variable)) {
                    let value = property.type_metadata.as_ref().map(|one| one.type_union.clone());

                    (Sort::Property, value, property.flags.is_static(), property.read_visibility == Visibility::Private)
                } else if let Some(constant) = found.constants.get(&written) {
                    let value = constant.type_metadata.as_ref().map(|one| one.type_union.clone());

                    (Sort::Constant, value, true, constant.visibility == Visibility::Private)
                } else if found.enum_cases.contains_key(&written) {
                    (Sort::Case, None, true, false)
                } else {
                    return None;
                };
            let value = match (value, sort) {
                (Some(value), _) => self.union(&value, Scope { class, member: u32::MAX }),
                (None, Sort::Case) => self.instance(class),
                (None, _) => ANY,
            };
            // A property takes the line of the class that declares it, whose effects cover the class's members.
            let declaring = match sort {
                Sort::Property => owner_of,
                _ => None,
            };
            let number = self.declarations.members.len() as u32;
            self.declarations.members.push(Member {
                rare: None,
                internal: false,
                set: Access::Open,
                mutates: false,
                open: false,
                effect: false,
                field: false,
                class,
                name: called,
                sort,
                at: OUTSIDE,
                is_static,
                private,
                is_async: false,
                parameters: Box::default(),
                hint: None,
                value: Some(value),
            });

            if let Some(declaring) = declaring {
                self.plain_member(number, declaring.as_bytes(), b"");
            }

            number
        };
        self.declarations.classes[class as usize].members.insert(called, member);

        Some(member)
    }

    /// The prelude's function `called`, taking it in the first time.
    pub(super) fn outside_global(&mut self, called: Name) -> Option<u32> {
        if !self.renamed.is_empty() {
            let written = self.tables.names.text(called).to_vec();
            if let Some(root) = self.root_name(&written) {
                let root = self.tables.names.intern(&root);
                return self.outside_global(root);
            }
        }
        if let Some(&member) = self.declarations.functions.get(&called) {
            return Some(member);
        }
        let written = word(self.tables.names.text(called));
        if self.prelude.get_function(written).is_none() {
            self.load_functions();
        }
        let found = self.prelude.get_function(written)?.clone();
        let member = self.outside_function(&found, 0);
        let full = self.tables.names.text(called).to_vec();
        let split = full.iter().rposition(|&byte| byte == b'\\');
        let (namespace, name) =
            split.map_or((b"".as_slice(), full.as_slice()), |split| (&full[..split], &full[split + 1..]));
        self.state(member, 0, namespace, name);
        self.plain_member(member, namespace, name);
        self.declarations.functions.insert(called, member);

        Some(member)
    }

    fn outside_function(&mut self, found: &FunctionLikeMetadata, class: u32) -> u32 {
        let number = self.declarations.members.len() as u32;
        let type_parameters: Box<[(Name, Option<At>)]> =
            found.template_types.keys().map(|one| (self.tables.names.intern(one.as_bytes()), None)).collect();
        let parameters: Box<[Parameter]> = found
            .parameters
            .iter()
            .map(|one| {
                let written = one.name.0.as_bytes();

                Parameter {
                    name: self.tables.names.intern(written.strip_prefix(b"$").unwrap_or(written)),
                    hint: None,
                    default: one.flags.has_default(),
                    variadic: one.flags.is_variadic(),
                    by_reference: one.flags.is_by_reference(),
                    taken: None,
                }
            })
            .collect();
        if found.flags.must_use() || found.attributes.iter().any(|one| one.name.as_bytes() == b"NoDiscard") {
            self.must_use.push(number);
        }
        self.declarations.members.push(Member {
            rare: (!type_parameters.is_empty()).then(|| Box::new(Rare { type_parameters, ..Rare::default() })),
            internal: false,
            set: Access::Open,
            mutates: false,
            open: false,
            effect: false,
            field: false,
            class,
            name: 0,
            sort: Sort::Method,
            at: OUTSIDE,
            is_static: found.method_metadata.as_ref().is_some_and(|one| one.is_static),
            private: found.method_metadata.as_ref().is_some_and(|one| one.visibility == Visibility::Private),
            is_async: false,
            parameters,
            hint: None,
            value: Some(ANY),
        });
        let scope = Scope { class, member: number };
        for (at, parameter) in found.parameters.iter().enumerate() {
            let mut of = parameter.type_metadata.as_ref().map_or(ANY, |one| self.union(&one.type_union, scope));
            if self.declarations.members[number as usize].parameters[at].variadic {
                of = self.types.make(Shape::List, 0, &[of]);
            }
            self.declarations.members[number as usize].parameters[at].taken = Some(of);
            // What a type that follows an argument sees when the argument is left out.
            let written = parameter.default_type.as_ref().map(|one| one.type_union.types.as_ref());
            let value = match written {
                Some([TAtomic::Null]) => Some(NULL),
                Some([TAtomic::Scalar(TScalar::Bool(bool))]) => bool.value.map(|one| if one { TRUE } else { FALSE }),
                _ => None,
            };
            if let Some(value) = value {
                self.defaults.insert((number, at as u32), value);
            }
        }
        let value = match found.return_type_metadata.as_ref() {
            Some(one) => self.union(&one.type_union, scope),
            None => ANY,
        };
        let member = &mut self.declarations.members[number as usize];
        member.value = Some(value);

        number
    }

    /// The type of the constant `called` that no class holds, as the prelude declares it.
    ///
    /// # Panics
    ///
    /// Panics when the constants this binary embeds do not decode.
    #[expect(clippy::expect_used, reason = "the constants are this binary's own bytes")]
    pub(super) fn outside_constant(&mut self, called: Name) -> Option<TypeId> {
        let constants = self.constants.get_or_insert_with(|| {
            let all: Vec<(Word, TUnion)> = mago_codex::metadata::decode_part(mago_prelude::ENCODED_CONSTANTS)
                .expect("the embedded constants decode");

            all.into_iter().collect()
        });
        let value = constants.get(&word(self.tables.names.text(called)))?.clone();

        Some(self.union(&value, Scope { class: 0, member: u32::MAX }))
    }

    pub(super) fn union(&mut self, of: &TUnion, scope: Scope) -> TypeId {
        of.types.iter().fold(NEVER, |all, one| {
            let one = self.atom(one, scope);
            self.types.unite(all, one)
        })
    }

    /// A class by the name the prelude writes, with `arguments`.
    fn classed(&mut self, called: Word, arguments: &[TypeId]) -> TypeId {
        let collection = match called.as_bytes() {
            b"Sharp\\List" => Some(Shape::List),
            b"Sharp\\Map" => Some(Shape::Map),
            b"Sharp\\Set" => Some(Shape::Set),
            _ => None,
        };
        if let Some(shape) = collection {
            return self.types.make(shape, 0, arguments);
        }
        let full = self.tables.names.intern(called.as_bytes());
        let class = match self.declarations.by_name.get(&full) {
            Some(&class) => Some(class),
            None => self.outside_class(full),
        };

        class.map_or(ANY, |class| self.types.make(Shape::Class, class, arguments))
    }

    fn template(&mut self, called: Word, scope: Scope) -> TypeId {
        let written = called.as_bytes();
        let at = |parameters: &[(Name, Option<At>)], names: &crate::Names| {
            parameters.iter().position(|one| names.text(one.0) == written).map(|at| at as u32)
        };
        if let Some(member) = self.declarations.members.get(scope.member as usize)
            && let Some(at) = at(member.type_parameters(), &self.tables.names)
        {
            return self.types.make(Shape::Parameter, (scope.member << 8) | at, &[]);
        }
        match at(&self.declarations.classes[scope.class as usize].parameters, &self.tables.names) {
            Some(at) => self.types.make(Shape::Parameter, 0x8000_0000 | (scope.class << 8) | at, &[]),
            None => ANY,
        }
    }

    fn atom(&mut self, of: &TAtomic, scope: Scope) -> TypeId {
        match of {
            TAtomic::Null => NULL,
            // Plain PHP's `mixed` holds `null` too, as `Any?` does.
            TAtomic::Mixed(mixed) if mixed.is_non_null() => MIXED,
            TAtomic::Mixed(_) => self.types.unite(NULL, MIXED),
            TAtomic::Void => VOID,
            TAtomic::Never => NEVER,
            TAtomic::Scalar(scalar) => match scalar {
                TScalar::Bool(bool) => match bool.value {
                    Some(true) => TRUE,
                    Some(false) => FALSE,
                    None => BOOL,
                },
                TScalar::Integer(_) => INT,
                TScalar::Float(_) => FLOAT,
                TScalar::String(string) if string.is_numeric => self.types.numeric(),
                TScalar::String(_) => TEXT,
                TScalar::ArrayKey => self.types.unite(INT, TEXT),
                TScalar::ClassLikeString(string) => {
                    let held = match string {
                        TClassLikeString::Generic { parameter_name, .. } => self.template(*parameter_name, scope),
                        TClassLikeString::Literal { value } => self.classed(*value, &[]),
                        TClassLikeString::OfType { constraint, .. } => self.union(constraint, scope),
                        TClassLikeString::Any { .. } => ANY,
                    };

                    self.classed(word("Sharp\\Class"), &[held])
                }
                TScalar::Generic | TScalar::Numeric => self.types.unwritable(),
            },
            TAtomic::Resource(_) => self.types.resource(),
            TAtomic::Object(TObject::WithProperties(_) | TObject::HasMethod(_) | TObject::HasProperty(_)) => {
                self.types.unwritable()
            }
            TAtomic::Object(TObject::Any) => OBJECT,
            TAtomic::Object(TObject::Named(named)) => {
                if named.is_static || named.is_this {
                    return self.instance(scope.class);
                }
                let arguments: Vec<TypeId> =
                    named.type_parameters.iter().flatten().map(|one| self.union(one, scope)).collect();

                self.classed(named.name, &arguments)
            }
            TAtomic::Object(TObject::Enum(case)) => self.classed(case.name, &[]),
            // A class the prelude only names, such as one of the standard library's own.
            TAtomic::Reference(TReference::Symbol { name, parameters, .. }) => {
                let arguments: Vec<TypeId> = parameters.iter().flatten().map(|one| self.union(one, scope)).collect();

                self.classed(*name, &arguments)
            }
            TAtomic::Array(TArray::List(list)) => {
                // `list{K, V}` names each of its elements, as a tuple does.
                if let Some(known) = &list.known_elements
                    && list.element_type.is_never()
                {
                    let all: Vec<TypeId> = known.values().map(|(_, one)| self.union(one, scope)).collect();

                    return self.types.make(Shape::Tuple, 0, &all);
                }
                let element = self.union(&list.element_type, scope);

                self.types.make(Shape::List, 0, &[element])
            }
            TAtomic::Array(TArray::Keyed(keyed)) => match &keyed.parameters {
                Some((key, value)) => {
                    let both = [self.union(key, scope), self.union(value, scope)];

                    // PHP# reads a plain `array<int, T>` as a list of `T`.
                    if both[0] == INT {
                        self.types.make(Shape::List, 1, &both[1..])
                    } else {
                        self.types.make(Shape::Map, 0, &both)
                    }
                }
                // An array shape that names its places in order is a tuple, and one that names keys is a map of them.
                None => match &keyed.known_items {
                    Some(items)
                        if !items.is_empty()
                            && items.keys().enumerate().all(|(place, key)| *key == ArrayKey::Integer(place as i64)) =>
                    {
                        let all: Vec<TypeId> = items.values().map(|(_, one)| self.union(one, scope)).collect();

                        self.types.make(Shape::Tuple, 0, &all)
                    }
                    Some(items) if items.keys().all(|key| matches!(key, ArrayKey::String(_))) => {
                        let held = items.values().fold(NEVER, |all, (_, one)| {
                            let one = self.union(one, scope);
                            self.types.unite(all, one)
                        });

                        self.types.make(Shape::Map, 0, &[TEXT, held])
                    }
                    _ => ANY,
                },
            },
            TAtomic::Array(TArray::Set(element)) => {
                let element = self.union(element, scope);

                self.types.make(Shape::Set, 0, &[element])
            }
            TAtomic::Iterable(iterable) => {
                let value = self.union(&iterable.value_type, scope);
                let key = self.union(&iterable.key_type, scope);
                let both = [value, key];

                self.types.make(
                    Shape::Iterable,
                    0,
                    &both[..if self.types.is_any(key) || self.types.holds(key, MIXED) { 1 } else { 2 }],
                )
            }
            // A plain `callable` takes any function, as a function type that names nothing.
            TAtomic::Callable(TCallable::Signature(signature))
                if matches!(signature.get_parameters(), [only] if only.is_variadic()
                    && only.get_type_signature().is_none_or(TUnion::is_mixed)) =>
            {
                self.types.make(Shape::Function, 0, &[])
            }
            TAtomic::Callable(TCallable::Signature(signature)) => {
                let mut all = vec![signature.get_return_type().map_or(ANY, |one| self.union(one, scope))];
                for parameter in signature.get_parameters() {
                    all.push(parameter.get_type_signature().map_or(ANY, |one| self.union(one, scope)));
                }

                self.types.make(Shape::Function, 0, &all)
            }
            TAtomic::GenericParameter(parameter) => self.template(parameter.parameter_name, scope),
            TAtomic::Variable(named) => self.variable(*named, scope),
            // Which of the two a test against one number gives, no type says.
            TAtomic::Conditional(conditional) if conditional.target.get_single_literal_int_value().is_some() => ANY,
            // No type here says which values are numeric, so such a test decides neither of its two results.
            TAtomic::Conditional(conditional)
                if conditional
                    .target
                    .types
                    .iter()
                    .any(|one| matches!(one, TAtomic::Scalar(TScalar::Generic | TScalar::Numeric))) =>
            {
                let then = self.union(&conditional.then, scope);
                let otherwise = self.union(&conditional.otherwise, scope);

                self.types.unite(then, otherwise)
            }
            TAtomic::Conditional(conditional) => {
                let subject = self.union(&conditional.subject, scope);
                let target = self.union(&conditional.target, scope);
                let all =
                    [subject, target, self.union(&conditional.then, scope), self.union(&conditional.otherwise, scope)];

                self.types.make(Shape::Conditional, u32::from(conditional.negated), &all)
            }
            _ => ANY,
        }
    }

    /// The type of the argument that the parameter `named` takes.
    fn variable(&mut self, named: Word, scope: Scope) -> TypeId {
        let written = named.as_bytes();
        let written = written.strip_prefix(b"$").unwrap_or(written);
        let at =
            self.declarations.members.get(scope.member as usize).and_then(|member| {
                member.parameters.iter().position(|one| self.tables.names.text(one.name) == written)
            });

        at.map_or(ANY, |at| self.types.make(Shape::Variable, (scope.member << 8) | at as u32, &[]))
    }

    /// Binds what the arguments left out of a call of `member` stand for in a type that follows them.
    pub(super) fn defaults(&mut self, member: u32, had: &[bool], given: &mut Given) {
        for (at, &had) in had.iter().enumerate() {
            if !had && let Some(&value) = self.defaults.get(&(member, at as u32)) {
                let variable = self.types.make(Shape::Variable, (member << 8) | at as u32, &[]);
                given.push((variable, value));
            }
        }
    }
}
