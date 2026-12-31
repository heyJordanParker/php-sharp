//! Spec section 11.1: an `out` type parameter is only handed out, and an `in` type parameter is only taken in.

use mago_syntax::cst::NodeKind;

use super::Checker;
use crate::declarations::Access;
use crate::declarations::At;
use crate::declarations::Sort;
use crate::types::NEVER;
use crate::types::Shape;
use crate::types::TypeId;

/// Which way a type goes: out of the class, into it, or both.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    Out,
    In,
    Both,
}

impl Way {
    fn turned(self) -> Self {
        match self {
            Self::Out => Self::In,
            Self::In => Self::Out,
            Self::Both => Self::Both,
        }
    }
}

impl Checker<'_> {
    /// Refuses each member of a class of the project, and each entry of its header, that uses a type parameter
    /// against the way its marker says it goes.
    pub(super) fn variances(&mut self) {
        for class in 1..self.declarations.classes.len() as u32 {
            let at = self.declarations.classes[class as usize].at;
            if at.file as usize >= self.tables.files.len() || self.ways(class).iter().all(|&way| way == Way::Both) {
                continue;
            }
            for hint in self.declarations.classes[class as usize].above.clone() {
                let above = self.hint(hint, class, u32::MAX);
                if self.breaks(class, above, Way::Out) {
                    self.found("invalid-template-parameter", hint);
                }
            }
            let mut members: Vec<u32> = self.declarations.classes[class as usize].members.values().copied().collect();
            members.sort_unstable();
            for member in members {
                self.member_variance(class, member);
            }
        }
    }

    /// Whether an object of `class` with the type arguments `taken` is one with `asked`: an `out` argument widens,
    /// an `in` argument goes either way, and any other stays what it is.
    pub(super) fn arguments_fit(&mut self, class: u32, taken: &[TypeId], asked: &[TypeId]) -> bool {
        let ways = if taken == asked { Vec::new() } else { self.ways(class) };

        taken.iter().zip(asked).enumerate().all(|(number, (&one, &other))| match ways.get(number) {
            // Today's check takes an `in` argument in either direction.
            Some(Way::In) => self.fits(other, one) || self.fits(one, other),
            // What names no type, or is not yet known, says nothing to hold the other side to.
            Some(Way::Both)
                if one != NEVER
                    && !self.types.is_any(other)
                    && self.types.shape(one) != Shape::Parameter
                    && self.types.shape(other) != Shape::Parameter =>
            {
                self.fits(one, other) && self.fits(other, one)
            }
            _ => self.fits(one, other),
        })
    }

    /// Whether the type argument `number` of `class` stays what it is, with no `out` or `in`.
    pub(super) fn stays(&self, class: u32, number: usize) -> bool {
        self.ways(class).get(number) == Some(&Way::Both)
    }

    /// The way each type parameter of `class` may go, as its `out` or `in` says.
    fn ways(&self, class: u32) -> Vec<Way> {
        let at = self.declarations.classes[class as usize].at;
        if at.file as usize >= self.tables.files.len() {
            return Vec::new();
        }
        let Some(list) = self.child(at, NodeKind::TypeParameterList) else {
            return Vec::new();
        };

        self.parts(list)
            .into_iter()
            .map(|one| match self.text(self.name(one)) {
                b"out" => Way::Out,
                b"in" => Way::In,
                _ => Way::Both,
            })
            .collect()
    }

    fn member_variance(&mut self, class: u32, member: u32) {
        let declared = &self.declarations.members[member as usize];
        let (sort, at, private, set) = (declared.sort, declared.at, declared.private, declared.set);
        let (count, is_static) = (declared.parameters.len(), declared.is_static);
        if private || at.file as usize >= self.tables.files.len() {
            return;
        }
        match sort {
            Sort::Method => {
                // What creates a value takes each part of it in.
                if self.kind(at) == NodeKind::NamedConstructor || (!is_static && self.builds_data(class, member, at)) {
                    return;
                }
                let returned = self.value_of(member);
                let mut broken = self.breaks(class, returned, Way::Out);
                for number in 0..count {
                    let taken = self.parameter_of(member, number);
                    broken |= self.breaks(class, taken, Way::In);
                }
                if broken {
                    let named = self.child(at, NodeKind::LocalIdentifier).unwrap_or(at);
                    self.found("invalid-template-parameter", named);
                }
            }
            Sort::Property => {
                let Some(written) = self.parts(at).first().copied() else {
                    return;
                };
                let way = if set != Access::Private && self.writable(written) { Way::Both } else { Way::Out };
                let held = self.value_of(member);
                if self.breaks(class, held, way) {
                    let named = self.named_property(written).unwrap_or(written);
                    self.found("invalid-template-parameter", named);
                }
            }
            _ => {}
        }
    }

    /// Whether the property `written` can be set after its object is built.
    fn writable(&self, written: At) -> bool {
        if self.kind(written) == NodeKind::ComputedProperty {
            return false;
        }
        let Some(hooks) = self.child(written, NodeKind::PropertyHookList) else {
            return true;
        };

        self.parts(hooks).into_iter().any(|hook| {
            let called = self.child(hook, NodeKind::LocalIdentifier);
            called.is_some_and(|one| self.text(self.name(one)) == b"set")
        })
    }

    /// Whether `of`, going `way`, uses a type parameter of `class` against its marker.
    fn breaks(&mut self, class: u32, of: TypeId, way: Way) -> bool {
        let shape = self.types.shape(of);
        let key = self.types.all[of as usize].key;
        let arguments = self.types.all[of as usize].arguments.clone();
        match shape {
            Shape::Parameter if key & 0x8000_0000 != 0 && (key & 0x7FFF_FFFF) >> 8 == class => {
                let marked = self.ways(class).get((key & 0xFF) as usize).copied().unwrap_or(Way::Both);

                marked != Way::Both && marked != way
            }
            // A function takes its parameters in and hands its result out.
            Shape::Function => arguments
                .iter()
                .enumerate()
                .any(|(number, &one)| self.breaks(class, one, if number == 0 { way } else { way.turned() })),
            Shape::Class => {
                let marked = self.ways(key);

                arguments.iter().enumerate().any(|(number, &one)| {
                    let way = match marked.get(number) {
                        Some(Way::Out) => way,
                        Some(Way::In) => way.turned(),
                        _ => Way::Both,
                    };
                    self.breaks(class, one, way)
                })
            }
            _ => arguments.iter().any(|&one| self.breaks(class, one, way)),
        }
    }
}
