//! The code a declaration holds outside a body: an attribute's arguments, a module's bindings and a law's claim.

use mago_syntax::cst::NodeKind;
use mago_syntax::parser::OWED_LAW_NAMES;

use crate::declarations::At;
use crate::types::ANY;
use crate::types::BOOL;
use crate::types::NEVER;
use crate::types::VOID;

use super::Checker;
use super::effects::Held;

/// What an attribute is written on, spec section 1.
#[derive(Clone, Copy)]
enum Place {
    Class,
    Method,
    Property,
    Parameter,
    /// A parameter that declares a property.
    Promoted,
    Constant,
}

/// The bits of `Attribute`'s flags.
const FUNCTION: u16 = 1 << 1;
const ALL: u16 = 0b111_1111;
const REPEATABLE: u16 = 1 << 7;

impl Place {
    /// The bits an attribute class needs one of to be written here.
    fn targets(self) -> u16 {
        match self {
            Self::Class => 1,
            Self::Method => 1 << 2,
            Self::Property => 1 << 3,
            Self::Constant => 1 << 4,
            Self::Parameter => 1 << 5,
            Self::Promoted => (1 << 3) | (1 << 5),
        }
    }
}

impl Checker<'_> {
    /// Checks the attributes, the bindings and the module laws of every file.
    pub(super) fn declared_values(&mut self) {
        for file in 0..self.tables.files.len() as u32 {
            for row in 0..self.tables.files[file as usize].len() as u32 {
                let at = At { file, row };
                if self.child(at, NodeKind::AttributeList).is_some() {
                    self.attributes_on(at);
                }
                match self.kind(at) {
                    NodeKind::Binding => self.binding(at),
                    NodeKind::ModuleMember => {
                        if let Some(law) = self.child(at, NodeKind::Law) {
                            self.law(0, law);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// Each attribute written on the declaration at `at`: its class, the place it is on, and its arguments.
    fn attributes_on(&mut self, at: At) {
        let place = match self.kind(at) {
            NodeKind::Class | NodeKind::Interface | NodeKind::Enum | NodeKind::Struct => Place::Class,
            NodeKind::Method | NodeKind::NamedConstructor => Place::Method,
            NodeKind::Property => Place::Property,
            NodeKind::FunctionLikeParameter => {
                if self.child(at, NodeKind::Modifier).is_some() {
                    Place::Promoted
                } else {
                    Place::Parameter
                }
            }
            NodeKind::ClassLikeConstant | NodeKind::EnumCase => Place::Constant,
            _ => return,
        };
        let mut used: Vec<u32> = Vec::new();
        for list in self.parts(at) {
            if self.kind(list) != NodeKind::AttributeList {
                continue;
            }
            for one in self.parts(list) {
                if self.kind(one) == NodeKind::Attribute {
                    self.attribute(one, place, &mut used);
                }
            }
        }
    }

    /// The attribute at `at`, written on `place`, after those of the classes `used`.
    fn attribute(&mut self, at: At, place: Place, used: &mut Vec<u32>) {
        let Some(named) = self.child(at, NodeKind::Identifier) else {
            return;
        };
        let full = self.name(named);
        let class = self.class_named(full, named);
        let mut marked = None;
        if let Some(class) = class {
            let declared = &self.declarations.classes[class as usize];
            let (kind, declared_at) = (declared.kind, declared.at);
            let sharp = (declared_at.file as usize) < self.tables.files.len();
            if kind != NodeKind::Class || !sharp && self.outside_trait(class) {
                self.found("non-class-used-as-attribute", named);
            } else if sharp && self.modified(declared_at, b"abstract") || !sharp && self.outside_abstract(class) {
                self.found("abstract-class-used-as-attribute", named);
            } else {
                marked = self.attribute_flags(class);
                match marked {
                    None => self.found("class-not-marked-as-attribute", named),
                    Some(flags) => {
                        if used.contains(&class) && flags & REPEATABLE == 0 {
                            self.found("attribute-not-repeatable", named);
                        }
                        used.push(class);
                        if flags & place.targets() == 0 {
                            self.found("invalid-attribute-target", named);
                        }
                    }
                }
            }
        } else {
            self.found_over("non-existent-class-like", named);
        }
        let constructor = class.filter(|_| marked.is_some()).and_then(|class| {
            let short = self.short_name(self.declarations.classes[class as usize].name);
            let instance = self.instance(class);
            let sharp = (self.declarations.classes[class as usize].at.file as usize) < self.tables.files.len();
            let called = if sharp { short } else { self.tables.names.intern(b"__construct") };

            self.find(instance, called).map(|(member, _)| member)
        });
        let arguments = self.child(at, NodeKind::PartialArgumentList).map(|list| self.parts(list)).unwrap_or_default();
        self.start(0, u32::MAX);
        let mut had =
            vec![false; constructor.map_or(0, |one| self.declarations.members[one as usize].parameters.len())];
        let mut unknown = false;
        for (position, partial) in arguments.into_iter().enumerate() {
            let Some(&argument) = self.parts(partial).first() else {
                continue;
            };
            let parts = self.parts(argument);
            let Some(&value) = parts.last() else {
                continue;
            };
            let slot = constructor.and_then(|member| {
                let parameters = &self.declarations.members[member as usize].parameters;
                let variadic = parameters.last().is_some_and(|one| one.variadic);
                let slot = match parts.as_slice() {
                    &[named, _] => {
                        let called = self.name(named);
                        parameters.iter().position(|one| one.name == called)
                    }
                    _ if position < parameters.len() => Some(position),
                    _ => variadic.then(|| parameters.len() - 1),
                };

                slot.map(|slot| (member, slot))
            });
            match slot {
                Some((_, slot)) => had[slot] = true,
                None if parts.len() == 2 && constructor.is_some() => {
                    self.found("invalid-named-argument", argument);
                    unknown = true;
                }
                None if marked.is_some() => self.found_once("too-many-arguments", at),
                None => {}
            }
            let wanted = slot.map_or(ANY, |(member, slot)| self.parameter_of(member, slot));
            let got = self.value(value, wanted);
            self.take(got, wanted, value, "invalid-argument", "possibly-null-argument");
        }
        let missing = constructor.is_some_and(|member| {
            self.declarations.members[member as usize]
                .parameters
                .iter()
                .zip(&had)
                .any(|(parameter, &had)| !had && !parameter.default && !parameter.variadic)
        });
        if missing && !unknown {
            self.found("too-few-arguments", at);
        }
    }

    /// Where the class `class` says it may be written as an attribute, when it is one.
    fn attribute_flags(&mut self, class: u32) -> Option<u16> {
        let declared = &self.declarations.classes[class as usize];
        if declared.at.file as usize >= self.tables.files.len() {
            return self.outside_attribute_flags(class);
        }
        let written = declared.attributes.clone().into_iter().find(|&one| {
            self.child(one, NodeKind::Identifier).is_some_and(|named| {
                let full = self.name(named);
                let short = self.short_name(full);

                self.text(short) == b"Attribute"
            })
        })?;
        let mut flags = 0;
        let end = self.tables.files[written.file as usize][written.row as usize].end;
        for row in written.row + 1..end {
            let one = At { file: written.file, row };
            if self.kind(one) != NodeKind::LocalIdentifier {
                continue;
            }
            let name = self.name(one);
            flags |= match self.text(name) {
                b"TARGET_CLASS" => Place::Class.targets(),
                b"TARGET_FUNCTION" => FUNCTION,
                b"TARGET_METHOD" => Place::Method.targets(),
                b"TARGET_PROPERTY" => Place::Property.targets(),
                b"TARGET_CLASS_CONSTANT" => Place::Constant.targets(),
                b"TARGET_PARAMETER" => Place::Parameter.targets(),
                b"TARGET_ALL" => ALL,
                b"IS_REPEATABLE" => REPEATABLE,
                _ => 0,
            };
        }

        // Only `IS_REPEATABLE` written leaves every target.
        Some(if flags & ALL == 0 { flags | ALL } else { flags })
    }

    /// What a module's binding builds its service with.
    fn binding(&mut self, at: At) {
        let Some(value) = self.child(at, NodeKind::BindingValue) else {
            return;
        };
        self.start(0, u32::MAX);
        // A module is no class, so its `this` has no type.
        self.this = ANY;
        self.parameters_of(at);
        for one in self.parts(value) {
            if self.kind(one) != NodeKind::Identifier {
                self.value(one, ANY);
            }
        }
    }

    /// Declares the parameters written at `at`.
    fn parameters_of(&mut self, at: At) {
        let Some(list) = self.child(at, NodeKind::FunctionLikeParameterList) else {
            return;
        };
        for parameter in self.parts(list) {
            let written = self.child(parameter, NodeKind::Hint);
            let taken = written.map_or(ANY, |hint| self.hint(hint, self.class, u32::MAX));
            if let Some(named) = self.child(parameter, NodeKind::DirectVariable) {
                let called = self.name(named);
                self.declare(called, taken, taken);
            }
        }
    }

    /// Refuses, at `named`, a law whose condition and claim name two or more cases of one enum and not every case.
    fn named_cases(&mut self, stated: &[At], named: At) {
        let mut cases: Vec<(u32, u32)> = Vec::new();
        for &written in stated {
            let end = self.tables.files[written.file as usize][written.row as usize].end;
            for row in written.row..end {
                let one = At { file: written.file, row };
                if self.kind(one) != NodeKind::PropertyAccess {
                    continue;
                }
                if let Some((class, member)) = self.named_member(one)
                    && self.declarations.members[member as usize].sort == crate::declarations::Sort::Case
                    && !cases.contains(&(class, member))
                {
                    cases.push((class, member));
                }
            }
        }
        let missed = cases.iter().any(|&(class, _)| {
            let written = cases.iter().filter(|one| one.0 == class).count();
            let declared = self.declarations.classes[class as usize]
                .members
                .values()
                .filter(|&&member| self.declarations.members[member as usize].sort == crate::declarations::Sort::Case)
                .count();

            written > 1 && written < declared
        });
        if missed {
            self.found("law-missing-case", named);
        }
    }

    /// The condition and the claim of the law at `at`, of the class `class`.
    pub(super) fn law(&mut self, class: u32, at: At) {
        self.start(class, u32::MAX);
        self.no_this = true;
        self.hold(Held::Law);
        let named = self.child(at, NodeKind::LocalIdentifier).map_or(0, |one| self.name(one));
        if OWED_LAW_NAMES.iter().any(|owed| owed.as_bytes() == self.text(named)) {
            let declared = self.declarations.classes[class as usize].at;
            self.effects.owed = self.child(declared, NodeKind::LocalIdentifier);
        }
        self.parameters_of(at);
        let mut stated: Vec<At> = self
            .parts(at)
            .into_iter()
            .filter(|&part| {
                let kind = self.kind(part);

                !matches!(kind, NodeKind::LocalIdentifier | NodeKind::FunctionLikeParameterList | NodeKind::Block)
            })
            .collect();
        if let Some(written) = self.child(at, NodeKind::LocalIdentifier) {
            self.named_cases(&stated, written);
        }
        let Some(claim) = stated.pop() else {
            return;
        };
        // What comes before the claim is the condition after `when`.
        for condition in stated {
            let held = self.value(condition, BOOL);
            if !self.fits(held, BOOL) {
                self.found("invalid-law", condition);
            }
            self.assume(condition, true);
        }
        self.value(claim, BOOL);
        if let Some(proof) = self.child(at, NodeKind::Block) {
            self.returns = VOID;
            self.law_body(class, named, proof);
            self.in_law = true;
            self.statement(proof);
            self.in_law = false;
        }
    }

    /// What the method at `at` writes after `when`: the one part of it that is an expression.
    pub(super) fn condition_of(&self, at: At) -> Option<At> {
        self.parts(at).into_iter().find(|&part| {
            !matches!(
                self.kind(part),
                NodeKind::AttributeList
                    | NodeKind::Modifier
                    | NodeKind::FunctionLikeReturnTypeHint
                    | NodeKind::LocalIdentifier
                    | NodeKind::TypeParameterList
                    | NodeKind::FunctionLikeParameterList
                    | NodeKind::BinaryOperator
                    | NodeKind::On
                    | NodeKind::Uses
                    | NodeKind::ConstructorInitializer
                    | NodeKind::MethodBody
            )
        })
    }

    /// The `when` of the method at `at`: a test with no effect, which its body starts from.
    pub(super) fn when(&mut self, at: At) {
        let Some(condition) = self.condition_of(at) else {
            return;
        };
        let (pure, building) = (self.effects.pure, self.effects.building);
        self.effects.building = false;
        self.hold(Held::Condition);
        let noted = self.noted.replace(Vec::new());
        let got = self.value(condition, BOOL);
        let named = std::mem::replace(&mut self.noted, noted).unwrap_or_default();
        (self.effects.pure, self.effects.building) = (pure, building);
        self.assume(condition, true);
        if !matches!(got, BOOL | NEVER) && !self.types.is_any(got) {
            self.found("invalid-condition", condition);
        }
        // A caller reaches each member the condition names, or it could not show that it holds.
        let needs = self.visibility(self.member);
        if named.into_iter().any(|member| self.visibility(member) < needs) {
            self.found("invalid-condition", condition);
        }
        if self.overrides(self.member) {
            self.found("invalid-condition", condition);
        }
    }

    /// How far `member` is reached: everywhere, from the classes below its own, or from its own alone.
    fn visibility(&self, member: u32) -> u8 {
        let one = &self.declarations.members[member as usize];
        if one.private {
            0
        } else if (one.at.file as usize) < self.tables.files.len() && self.modified(one.at, b"protected") {
            1
        } else {
            2
        }
    }

    /// Whether `member` is a method that a class or an interface above its own declares too.
    fn overrides(&mut self, member: u32) -> bool {
        let one = &self.declarations.members[member as usize];
        let (class, called, fixed) = (one.class, one.name, one.is_static);
        let own = self.declarations.classes[class as usize].name;

        !fixed
            && called != self.short_name(own)
            && self
                .ancestors(class)
                .into_iter()
                .any(|above| self.declarations.classes[above as usize].members.contains_key(&called))
    }
}
