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

impl Checker<'_> {
    /// Checks the attributes, the bindings and the module laws of every file.
    pub(super) fn declared_values(&mut self) {
        for file in 0..self.tables.files.len() as u32 {
            for row in 0..self.tables.files[file as usize].len() as u32 {
                let at = At { file, row };
                match self.kind(at) {
                    NodeKind::Attribute => self.attribute(at),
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

    /// The arguments of the attribute at `at`, against what its class's constructor takes.
    fn attribute(&mut self, at: At) {
        let Some(named) = self.child(at, NodeKind::Identifier) else {
            return;
        };
        let Some(list) = self.child(at, NodeKind::PartialArgumentList) else {
            return;
        };
        let full = self.name(named);
        let constructor = self.class_named(full, named).and_then(|class| {
            let short = self.short_name(self.declarations.classes[class as usize].name);
            let instance = self.instance(class);

            self.find(instance, short).map(|(member, _)| member)
        });
        self.start(0, u32::MAX);
        for (position, partial) in self.parts(list).into_iter().enumerate() {
            let Some(&argument) = self.parts(partial).first() else {
                continue;
            };
            let parts = self.parts(argument);
            let Some(&value) = parts.last() else {
                continue;
            };
            let slot = constructor.and_then(|member| {
                let parameters = &self.declarations.members[member as usize].parameters;
                let slot = match parts.as_slice() {
                    &[named, _] => {
                        let called = self.name(named);
                        parameters.iter().position(|one| one.name == called)
                    }
                    _ => (position < parameters.len()).then_some(position),
                };

                slot.map(|slot| (member, slot))
            });
            let wanted = slot.map_or(ANY, |(member, slot)| self.parameter_of(member, slot));
            let got = self.value(value, wanted);
            self.take(got, wanted, value, "invalid-argument", "possibly-null-argument");
        }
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

    /// The condition and the claim of the law at `at`, of the class `class`.
    pub(super) fn law(&mut self, class: u32, at: At) {
        self.start(class, u32::MAX);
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
        let Some(claim) = stated.pop() else {
            return;
        };
        // What comes before the claim is the condition after `when`.
        for condition in stated {
            self.value(condition, BOOL);
            self.assume(condition, true);
        }
        self.value(claim, BOOL);
        if let Some(proof) = self.child(at, NodeKind::Block) {
            self.returns = VOID;
            self.statement(proof);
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
