//! The type arguments a generic class or method needs, spec section 11: a type and a static member write them, and
//! `new`, a call, a method value and a case of a generic enum take what they leave out from what goes in or comes out.

use mago_syntax::cst::NodeKind;

use crate::declarations::At;
use crate::types::NULL;
use crate::types::Shape;
use crate::types::TypeId;

use super::Checker;
use super::Given;

/// The bit of a type parameter's key that says a class declares it.
const OF_CLASS: u32 = 0x8000_0000;

impl Checker<'_> {
    /// Refuses each type the sources write with too few or too many type arguments. `typeof` names a class alone.
    pub(super) fn written_type_arguments(&mut self) {
        for file in 0..self.tables.files.len() as u32 {
            let mut alone = None;
            for row in 0..self.tables.files[file as usize].len() as u32 {
                let at = At { file, row };
                match self.kind(at) {
                    NodeKind::TypeOf => alone = self.child(at, NodeKind::Hint).map(|hint| hint.row),
                    NodeKind::Hint if alone != Some(row) => self.hint_arguments(at),
                    _ => {}
                }
            }
        }
    }

    fn hint_arguments(&mut self, at: At) {
        let Some(&inner) = self.parts(at).first() else {
            return;
        };
        let (named, given) = match self.kind(inner) {
            NodeKind::Identifier | NodeKind::LocalIdentifier => (inner, 0),
            NodeKind::GenericHint => {
                let parts = self.parts(inner);
                let Some(&named) = parts.first() else {
                    return;
                };

                (named, parts.get(1).map_or(0, |&list| self.parts(list).len()))
            }
            _ => return,
        };
        let called = self.name(named);
        let short = self.short_name(called);
        let (required, count) = match self.text(short) {
            // A bare `List` is a list of any value.
            b"List" => (0, 1),
            b"Set" => (1, 1),
            b"Map" => (2, 2),
            _ => match self.class_named(called, named) {
                Some(class) => {
                    (self.required_parameters(class), self.declarations.classes[class as usize].parameters.len())
                }
                None => return,
            },
        };
        if given < required {
            self.found("missing-template-parameter", at);
        } else if given > count && count > 0 {
            self.found("excess-template-parameter", at);
        }
    }

    /// How many type parameters of `class` have no default, which plain PHP alone gives one.
    fn required_parameters(&self, class: u32) -> usize {
        match self.outside.get(&class).and_then(|&written| self.prelude.get_class_like(written)) {
            Some(found) => found.template_types.values().take_while(|template| template.default.is_none()).count(),
            None => self.declarations.classes[class as usize].parameters.len(),
        }
    }

    /// Whether a type parameter of the class or the member `owner` writes, which has `count` of them, takes a type from
    /// neither `given` nor the type `wanted` of where `made`, a type that names them, goes. The first `written` of them
    /// are written.
    pub(super) fn unfixed(
        &mut self,
        owner: u32,
        written: usize,
        count: usize,
        given: &Given,
        made: TypeId,
        wanted: TypeId,
    ) -> bool {
        if count == 0 {
            return false;
        }
        let mut fixed = given.clone();
        let wanted = self.types.without(wanted, NULL);
        if self.types.shape(made) == Shape::Parameter {
            if !self.types.is_any(wanted) {
                self.learn(made, wanted, &mut fixed);
            }
        } else if !self.types.all[wanted as usize].arguments.is_empty() {
            if self.types.shape(wanted) != self.types.shape(made) {
                return false;
            }
            self.learn(made, wanted, &mut fixed);
        }

        if std::env::var_os("TABLES_TRACE").is_some() {
            let shown: Vec<_> = fixed
                .iter()
                .map(|&(p, t)| (self.types.shape(p), self.types.all[p as usize].key, self.types.shape(t)))
                .collect();
            eprintln!(
                "unfixed owner {owner} made {:?} wanted {:?} {shown:?}",
                self.types.shape(made),
                self.types.shape(wanted)
            );
        }
        // A plain value that fixes one as a type PHP# can't write leaves it unfixed.
        (written as u32..count as u32).any(|number| {
            let key = owner | number;

            // A type parameter is one by its key, readonly or not.
            let of_it = fixed.iter().find(|&&(parameter, _)| {
                self.types.shape(parameter) == Shape::Parameter && self.types.all[parameter as usize].key == key
            });

            of_it.is_none_or(|&(_, to)| self.types.holds_unwritable(to))
        })
    }

    /// Refuses `at`, a `new`, a call or a value of `class` that leaves a type parameter of the class unfixed.
    pub(super) fn unfixed_of_class(&mut self, class: u32, given: &Given, wanted: TypeId, at: At) {
        let count = self.required_parameters(class);
        let instance = self.instance(class);
        let owner = OF_CLASS | (class << 8);
        // The type arguments `new` writes fix their parameters.
        let written = self.child(at, NodeKind::TypeArgumentList).map_or(0, |list| self.parts(list).len());
        // A class name alone gives each parameter itself, which fixes nothing.
        let learned: Given = given
            .iter()
            .enumerate()
            .filter(|&(number, &(parameter, to))| number < written || parameter != to)
            .map(|(_, &one)| one)
            .collect();
        if self.unfixed(owner, written, count, &learned, instance, wanted) {
            self.found_once("missing-template-parameter", at);
        }
    }

    /// Refuses `at`, a call or a method value of `member` that leaves a type parameter of the method unfixed, where
    /// `made` names them and goes where `wanted` is.
    pub(super) fn unfixed_of_member(&mut self, member: u32, given: &Given, made: TypeId, wanted: TypeId, at: At) {
        // Plain PHP's engine carries no type argument, so its methods need none.
        if self.declarations.members[member as usize].at.file as usize >= self.tables.files.len() {
            return;
        }
        let count = self.declarations.members[member as usize].type_parameters().len();
        let written = self.child(at, NodeKind::TypeArgumentList).map_or(0, |list| self.parts(list).len());
        if written < count && self.unfixed(member << 8, written, count, given, made, wanted) {
            self.found_once("missing-template-parameter", at);
        }
    }

    /// The class that `before`, a bare class name before a member, names, when it has type parameters.
    pub(super) fn bare_generic(&mut self, before: At) -> Option<u32> {
        if self.kind(before) != NodeKind::ConstantAccess {
            return None;
        }
        let of = self.static_target(before)?;
        let class = (self.types.shape(of) == Shape::Class).then(|| self.types.all[of as usize].key)?;

        // Plain PHP keeps one set of static members for all of a class's type arguments.
        let ours = !self.outside.contains_key(&class);

        (ours && !self.declarations.classes[class as usize].parameters.is_empty()).then_some(class)
    }
}
