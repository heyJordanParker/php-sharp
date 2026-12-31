//! The effects a function type lists, and the values held to them, spec section 29: a function type without `uses`
//! is pure, except a parameter's, which takes on what each call passes.

use mago_hash::HashMap;

use super::Checker;
use super::effects::TAKES_OTHER;
use crate::declarations::At;
use crate::types::NULL;
use crate::types::Shape;
use crate::types::TypeId;

/// The key of a function type says what it may do, or what one value of it does: 0 for one that takes on what each
/// call passes, [`PURE`] for one with no `uses`, a later number for the list it writes, and [`SOURCE`] with a place in
/// [`Values::sources`] for a lambda or a method value.
const PURE: u32 = 1;
const SOURCE: u32 = 1 << 31;

/// A value a function type holds, to judge once the effects are solved.
struct Held {
    at: At,
    code: &'static str,
    value: u32,
    wanted: u32,
}

#[derive(Default)]
pub(super) struct Values {
    /// The list each `uses` a function type writes gives.
    listed: Vec<Vec<u32>>,
    /// What running each lambda or method value calls.
    pub(super) sources: Vec<Box<[u32]>>,
    held: Vec<Held>,
}

impl Values {
    /// The effects each `uses` a function type writes lists, the first for the key after [`PURE`].
    pub(super) fn listed(&self) -> &[Vec<u32>] {
        &self.listed
    }
}

impl Checker<'_> {
    /// The key of a function type written with the `uses` at `uses`.
    pub(super) fn function_cap(&mut self, uses: Option<At>) -> u32 {
        let Some(uses) = uses else {
            return PURE;
        };
        let mut listed = Vec::new();
        for one in self.parts(uses) {
            let called = self.name(one);
            if self.text(called) != b"none" {
                listed.push(self.effect_named(called, one));
            }
        }
        let place = self.values.listed.iter().position(|one| *one == listed).unwrap_or_else(|| {
            self.values.listed.push(listed);
            self.values.listed.len() - 1
        });

        PURE + 1 + place as u32
    }

    /// The type `of` as a parameter writes it, where no `uses` takes on what each call passes.
    pub(super) fn taking(&mut self, of: TypeId) -> TypeId {
        let made = &self.types.all[of as usize];
        match made.shape {
            Shape::Function if made.key == PURE => {
                let arguments = made.arguments.clone();

                self.types.make(Shape::Function, 0, &arguments)
            }
            Shape::Union if self.types.holds(of, NULL) => {
                let rest = self.types.without(of, NULL);
                let rest = self.taking(rest);

                self.types.unite(rest, NULL)
            }
            _ => of,
        }
    }

    /// The key of a function value that runs `calls`.
    pub(super) fn function_source(&mut self, calls: &[u32]) -> u32 {
        if calls.is_empty() {
            return 0;
        }
        self.values.sources.push(calls.into());

        SOURCE | (self.values.sources.len() - 1) as u32
    }

    /// The key of a method value of `member`.
    pub(super) fn method_source(&mut self, member: u32) -> u32 {
        self.function_source(&[member | TAKES_OTHER])
    }

    /// Notes each function value in `value` that a place of the type `wanted` holds, to judge at `at` with `code`.
    pub(super) fn holds_functions(&mut self, value: TypeId, wanted: TypeId, at: At, code: &'static str) {
        if value == wanted {
            return;
        }
        let (from, to) = (self.types.shape(value), self.types.shape(wanted));
        if from == Shape::Union || to == Shape::Union {
            let all = |of: TypeId, shape: Shape| {
                if shape == Shape::Union { self.types.all[of as usize].arguments.to_vec() } else { vec![of] }
            };
            let (values, places) = (all(value, from), all(wanted, to));
            for &one in &values {
                for &place in &places {
                    if self.types.shape(one) == self.types.shape(place) {
                        self.holds_functions(one, place, at, code);
                    }
                }
            }

            return;
        }
        if from != to {
            return;
        }
        if from == Shape::Function {
            let value = self.types.all[value as usize].key;
            let wanted = self.types.all[wanted as usize].key;
            if value != 0 && wanted != 0 && wanted & SOURCE == 0 {
                self.values.held.push(Held { at, code, value, wanted });
            }

            return;
        }
        if matches!(from, Shape::List | Shape::Set | Shape::Map | Shape::Tuple) {
            let taken = self.types.all[value as usize].arguments.clone();
            let asked = self.types.all[wanted as usize].arguments.clone();
            for (one, place) in taken.into_iter().zip(asked) {
                self.holds_functions(one, place, at, code);
            }
        }
    }

    /// How many function values are left to judge.
    pub(super) fn values_held(&self) -> usize {
        self.values.held.len()
    }

    /// Judges none of the function values noted since there were `held`.
    pub(super) fn drop_values(&mut self, held: usize) {
        self.values.held.truncate(held);
    }

    /// Whether any function value is left to judge.
    pub(super) fn holds_any(&self) -> bool {
        !self.values.held.is_empty()
    }

    /// Refuses each function value with an effect the type that holds it does not list.
    pub(super) fn refuse_values(&mut self, reached: &HashMap<u32, mago_hash::HashSet<u32>>) {
        let mut refused: HashMap<(u32, u32), ()> = HashMap::default();
        for held in std::mem::take(&mut self.values.held) {
            let found = if held.value & SOURCE != 0 {
                let calls = self.values.sources[(held.value & !SOURCE) as usize].clone();

                calls.iter().flat_map(|&entry| self.effects_of(entry, reached)).collect()
            } else if held.value > PURE {
                self.values.listed[(held.value - PURE - 1) as usize].clone()
            } else {
                continue;
            };
            let allowed = if held.wanted > PURE {
                self.values.listed[(held.wanted - PURE - 1) as usize].clone()
            } else {
                Vec::new()
            };
            if found.into_iter().any(|effect| !self.covered(effect, &allowed))
                && refused.insert((held.at.file, held.at.row), ()).is_none()
            {
                self.found(held.code, held.at);
            }
        }
    }
}
