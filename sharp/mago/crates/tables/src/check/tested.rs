//! The type each runtime test reads while the code runs, which compiling writes into the compiled program: a test by
//! `is`, `as`, a `match` arm, a `catch` clause or `typeof` of a type the engine tests by its whole text.

use mago_syntax::cst::NodeKind;

use super::Checker;
use super::Given;
use crate::Name;
use crate::declarations::At;
use crate::declarations::Sort;
use crate::types::ANY;
use crate::types::INTERSECTION;
use crate::types::MIXED;
use crate::types::NEVER;
use crate::types::NULL;
use crate::types::OBJECT;
use crate::types::Shape;
use crate::types::TypeId;

impl Checker<'_> {
    /// Keeps the type each type pattern of `pattern`, which tests a value of `tested`, reads, and the `List<Any?>`
    /// a list pattern's first test reads.
    pub(super) fn tests(&mut self, pattern: At, tested: TypeId) {
        let parts = self.parts(pattern);
        match self.kind(pattern) {
            NodeKind::ListPattern => {
                let element = self.types.unite(MIXED, NULL);
                let read = self.types.make(Shape::List, 0, &[element]);
                self.reads(pattern, read);
                self.asks_only_for_null(pattern, tested);
                let list = self.types.without(tested, NULL);
                let element = if self.types.shape(list) == Shape::List { self.types.argument(list, 0) } else { ANY };
                for part in parts {
                    self.tests(part, element);
                }
            }
            NodeKind::PropertyPattern => {
                let named = self.child(pattern, NodeKind::LocalIdentifier).map(|one| self.name(one));
                let object = self.types.without(tested, NULL);
                let held = match named.and_then(|named| self.find(object, named)) {
                    Some((member, given)) => {
                        let declared = self.value_of(member);

                        self.apply(declared, &given)
                    }
                    None => ANY,
                };
                for part in parts {
                    self.tests(part, held);
                }
            }
            NodeKind::RestPattern => {
                if let Some(hint) = self.child(pattern, NodeKind::Hint) {
                    self.test(hint, tested);
                }
            }
            NodeKind::TypePattern => {
                let hint = self.child(pattern, NodeKind::Hint);
                // Its properties are those of the type it tests, and a case's are not known by its name.
                let named = match hint {
                    Some(hint) if self.case(hint).is_none() => self.hint(hint, self.class, self.member),
                    _ => ANY,
                };
                for part in parts {
                    if self.kind(part) == NodeKind::FieldsPattern {
                        // A case's fields are tested by the types the tested value gives them.
                        let held = hint.map_or_else(Vec::new, |hint| self.case_fields(hint, tested));
                        for (at, field) in self.parts(part).into_iter().enumerate() {
                            self.tests(field, held.get(at).copied().unwrap_or(ANY));
                        }
                    } else {
                        self.tests(part, named);
                    }
                }
                if let Some(hint) = hint {
                    self.test(hint, tested);
                }
            }
            NodeKind::Hint => {}
            _ => {
                for part in parts {
                    self.tests(part, tested);
                }
            }
        }
    }

    /// The type of each field of the case `hint` names, in a value of `tested`, and none for any other hint.
    fn case_fields(&mut self, hint: At, tested: TypeId) -> Vec<TypeId> {
        let of = self.types.without(tested, NULL);
        let Some(named) = self.parts(hint).first().map(|&one| self.name(one)) else {
            return Vec::new();
        };
        if self.types.shape(of) != Shape::Class {
            return Vec::new();
        }
        let text = self.tables.names.text(named);
        let case = text.rsplit(|&byte| byte == b'\\').next().unwrap_or(text).to_vec();
        let case = self.tables.names.intern(&case);
        let class = self.types.all[of as usize].key;
        let Some(&member) = self.declarations.classes[class as usize].members.get(&case) else {
            return Vec::new();
        };
        if self.declarations.members[member as usize].sort != Sort::Case {
            return Vec::new();
        }
        let mut given = Given::new();
        self.own(of, &mut given);

        (0..self.declarations.members[member as usize].parameters.len())
            .map(|at| {
                let declared = self.parameter_of(member, at);

                self.apply(declared, &given)
            })
            .collect()
    }

    /// Keeps the type the test of the hint at `hint`, of a value of `tested`, reads, when the engine tests it by its
    /// whole text.
    pub(super) fn test(&mut self, hint: At, tested: TypeId) {
        // Nothing fixes the type arguments of a generic enum whose value a missing name gives.
        if (self.types.is_lost(tested) || tested == NEVER)
            && let Some(named) = self.case(hint)
            && self.generic_enum(named, hint)
        {
            self.found("missing-template-parameter", hint);
        }
        // A case is one of its enum's values and no type, so only a generic enum's reads type arguments.
        if let Some(named) = self.case(hint) {
            if let Some(case) = self.generic_case(named, tested) {
                self.reads(hint, case);
            }

            return;
        }
        let of = self.hint(hint, self.class, self.member);
        if self.read_whole(hint, of) {
            self.reads(hint, of);
        }
        let element = self.types.unite(MIXED, NULL);
        if self.types.shape(of) == Shape::List && self.types.argument(of, 0) == element {
            self.asks_only_for_null(hint, tested);
        }
    }

    /// Keeps that the test of `List<Any?>` at `at`, of a value of `tested`, asks only whether the value is null, when
    /// every other value of it is a `List`.
    fn asks_only_for_null(&mut self, at: At, tested: TypeId) {
        let held = self.types.without(tested, NULL);
        let held = self.thaw(held);
        let lists = match self.types.shape(held) {
            Shape::Union => {
                let members = self.types.all[held as usize].arguments.clone();

                members.iter().all(|&one| matches!(self.types.shape(one), Shape::List | Shape::Tuple))
            }
            shape => matches!(shape, Shape::List | Shape::Tuple),
        };
        if lists && !self.handed.contains(&at.file) {
            self.answers.entry(at.file).or_default().only_null.push(at.row);
        }
    }

    /// Keeps what a `catch` of the type at `hint` reads, each member of a union by itself, since each catches its own.
    pub(super) fn caught_tests(&mut self, hint: At) {
        let written = self.inner_hint(hint);
        if self.kind(written) == NodeKind::UnionHint {
            for member in self.parts(written) {
                self.caught_tests(member);
            }
        } else {
            self.test(hint, ANY);
        }
    }

    /// Keeps what `typeof` of the type at `hint` reads: the type of any but a class alone, `Self`, and a generic class
    /// whose objects carry no type arguments, as a plain PHP one.
    pub(super) fn typeof_test(&mut self, hint: At) -> TypeId {
        let of = self.hint(hint, self.class, self.member);
        // `Self` is no type of its own here: it is the class the method is called on, which PHP's `static` names.
        if of == ANY {
            return of;
        }
        let written = self.kind(self.inner_hint(hint));
        let records = match written {
            // A bare name is a class, which PHP's `X::class` names, unless it is a type parameter or a keyword.
            NodeKind::LocalIdentifier | NodeKind::Identifier => {
                self.types.shape(of) == Shape::Parameter || self.is_keyword(self.inner_hint(hint))
            }
            // Of the classes with type arguments, only PHP#'s own carry them on their objects.
            NodeKind::GenericHint if self.types.shape(of) == Shape::Class && !self.is_trait(of) => {
                let class = self.types.all[of as usize].key;
                let declared = &self.declarations.classes[class as usize];

                !declared.parameters.is_empty() && self.sharp(class) || self.text(declared.name) == b"Sharp\\Class"
            }
            _ => true,
        };
        if !records {
            return of;
        }
        self.reads(hint, of);

        of
    }

    /// Whether the name at `at` is one the language keeps for a type, as `int`.
    fn is_keyword(&self, at: At) -> bool {
        let written = self.text(self.name(at));
        let keywords: [&[u8]; 13] = [
            b"void",
            b"never",
            b"null",
            b"true",
            b"false",
            b"bool",
            b"int",
            b"float",
            b"string",
            b"object",
            b"mixed",
            b"iterable",
            b"array",
        ];

        written == b"Any" || keywords.iter().any(|keyword| written.eq_ignore_ascii_case(keyword))
    }

    /// The type the hint at `hint` writes, inside the rows that only hold it.
    fn inner_hint(&self, hint: At) -> At {
        let mut written = hint;
        while matches!(self.kind(written), NodeKind::Hint | NodeKind::ParenthesizedHint)
            && let Some(&inner) = self.parts(written).first()
        {
            written = inner;
        }

        written
    }

    /// A case of a generic enum takes the type arguments of the value it tests, as `Result.Err` takes those of a
    /// `Result<Order, PaymentError>`, spec section 31.
    fn generic_case(&mut self, named: Name, tested: TypeId) -> Option<TypeId> {
        let text = self.tables.names.text(named);
        let split = text.iter().rposition(|&byte| byte == b'\\')?;
        let case = text[split + 1..].to_vec();
        let case = self.tables.names.intern(&case);
        let held = &self.types.all[tested as usize];
        if held.shape != Shape::Class || self.declarations.classes[held.key as usize].parameters.is_empty() {
            return None;
        }

        Some(self.types.make(Shape::Case, case, &[tested]))
    }

    /// Whether the enum of the case `named` takes type parameters.
    fn generic_enum(&mut self, named: Name, at: At) -> bool {
        let text = self.tables.names.text(named);
        let Some(split) = text.iter().rposition(|&byte| byte == b'\\') else {
            return false;
        };
        let enumeration = text[..split].to_vec();
        let enumeration = self.tables.names.intern(&enumeration);

        self.class_named(enumeration, at)
            .is_some_and(|class| !self.declarations.classes[class as usize].parameters.is_empty())
    }

    /// Whether the engine tests the type `of`, written at `hint`, by its whole text: a type parameter, a generic class
    /// with its type arguments, a collection, a class value, `Any`, `Object`, a tuple, a function type, a union, an
    /// intersection, a nullable type or a plain PHP trait, and never a class or a scalar alone.
    fn read_whole(&self, hint: At, of: TypeId) -> bool {
        let composite = matches!(
            self.kind(self.inner_hint(hint)),
            NodeKind::GenericHint
                | NodeKind::UnionHint
                | NodeKind::IntersectionHint
                | NodeKind::NullableHint
                | NodeKind::TupleHint
                | NodeKind::FunctionHint
        );

        composite || of == MIXED || of == OBJECT || self.types.shape(of) == Shape::Parameter || self.is_trait(of)
    }

    fn is_trait(&self, of: TypeId) -> bool {
        self.types.shape(of) == Shape::Class
            && self.declarations.classes[self.types.all[of as usize].key as usize].kind == NodeKind::Trait
    }

    /// The class a type parameter written as a class, in `new TItem()` or `TItem.make()`, is bound by, spec section
    /// 11, with the parameter, which the code reads while it runs.
    pub(super) fn parameter_class(&mut self, short: Name, at: At) -> Option<(u32, TypeId)> {
        let method = self.declarations.members.get(self.member as usize).and_then(|owner| {
            owner.type_parameters().iter().position(|one| one.0 == short).map(|at| (self.member << 8) | at as u32)
        });
        let parameters = &self.declarations.classes[self.class as usize].parameters;
        let class = || {
            let number = parameters.iter().position(|one| one.0 == short)? as u32;

            Some(0x8000_0000 | (self.class << 8) | number)
        };
        let key = method.or_else(class)?;
        let parameter = self.types.make(Shape::Parameter, key, &[]);
        let bound = self.bound_of(parameter)?;
        let classes = self.bound_classes(bound);
        let &first = classes.first()?;
        self.reads(at, parameter);
        if !self.handed.contains(&at.file) {
            self.answers.entry(at.file).or_default().bounds.push((at.row, classes.into_boxed_slice()));
        }

        Some((first, parameter))
    }

    /// The classes a value of the bound `bound` can be: its class, the first one written of an intersection, and each
    /// one of a union.
    fn bound_classes(&self, bound: TypeId) -> Vec<u32> {
        let held = &self.types.all[bound as usize];
        match held.shape {
            Shape::Class => vec![held.key],
            Shape::Any if held.key == INTERSECTION => {
                held.arguments.iter().flat_map(|&one| self.bound_classes(one)).take(1).collect()
            }
            Shape::Union => held.arguments.iter().flat_map(|&one| self.bound_classes(one)).collect(),
            _ => Vec::new(),
        }
    }

    /// Keeps that the test at `at` reads `of`.
    pub(super) fn reads(&mut self, at: At, of: TypeId) {
        if !self.handed.contains(&at.file) {
            self.answers.entry(at.file).or_default().tested.push((at.row, of));
        }
    }
}
