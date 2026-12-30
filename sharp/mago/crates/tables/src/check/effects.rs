//! Which methods have an effect, spec section 29, and what a method runs after it maps its routes.
//!
//! A method has an effect when it is declared with one, or calls a method that has one. The walk records each call,
//! and the answers come once every body is walked. Building and reading data has no effect, spec sections 1, 6.1 and
//! 29: a constructor, an initial value, a property's accessor, and each method of a struct or an enum. A law holds only
//! over code with no effect that changes nothing, spec section 28.

use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_syntax::cst::NodeKind;

use super::Checker;
use crate::declarations::At;
use crate::types::NULL;
use crate::types::Shape;
use crate::types::TypeId;

/// The callee of a call that has an effect whatever method it reaches, as an `emit` and an `extern` line's `uses` say.
pub(super) const EFFECT: u32 = u32::MAX;

/// The callee a write of what existed before a body stands for.
pub(super) const CHANGE: u32 = u32::MAX - 1;

#[derive(Default)]
pub(super) struct Effects {
    /// What the method being checked has called, in the order it runs.
    pub(super) made: Vec<u32>,
    /// Whether it has mapped a route.
    pub(super) routed: bool,
    /// How many calls mapped a route, over every method.
    mapped: u32,
    /// How many loops are around the current row.
    loops: u32,
    /// The calls of those loops that no route comes before.
    looped: Vec<(u32, At, Vec<u32>)>,
    /// Each method with a method it calls.
    calls: Vec<(u32, u32)>,
    /// The calls each method runs after its first route, with what running each one calls.
    after: Vec<(u32, At, Vec<u32>)>,
    /// Whether each `extern` line gives an effect: to a class and its method, or to a class or function and no method.
    externs: HashMap<(Vec<u8>, Vec<u8>), bool>,
    /// The number of the body being walked, when it may have no effect, with whether it may change nothing either.
    pub(super) pure: Option<(u32, bool)>,
    /// Whether the body being walked builds an object, which its writes of `this` are part of.
    pub(super) building: bool,
    /// Where a law the class owes is refused, as no line of the file states it.
    pub(super) owed: Option<At>,
    bodies: u32,
    /// The calls of such bodies, with what running each one calls.
    held: Vec<(u32, bool, At, Vec<u32>)>,
}

impl Checker<'_> {
    /// Reads each `extern` line.
    pub(super) fn externs(&mut self) {
        for file in 0..self.tables.files.len() as u32 {
            for row in 0..self.tables.files[file as usize].len() as u32 {
                let at = At { file, row };
                if self.kind(at) != NodeKind::Extern {
                    continue;
                }
                let Some(uses) = self.child(at, NodeKind::Uses) else {
                    continue;
                };
                let gives = self.parts(uses).into_iter().any(|one| self.text(self.name(one)) != b"none");
                let Some(target) = self.child(at, NodeKind::Identifier) else {
                    continue;
                };
                let full = self.text(self.name(target)).to_vec();
                // The line names its target as written, and its method follows the last dot or the type parameters.
                let written = self.text(self.name(at));
                let method = self.child(at, NodeKind::LocalIdentifier).map(|one| self.text(self.name(one)));
                let dotted = written.iter().rposition(|&byte| byte == b'.').map(|dot| &written[dot + 1..]);
                let method = method.or(dotted).unwrap_or_default().to_vec();
                self.effects.externs.insert((full, method), gives);
            }
        }
    }

    /// Whether an `extern` line gives an effect to the method `method` of `class`: the method's own line says, and
    /// else the line of the whole class.
    pub(super) fn externed(&self, class: &[u8], method: &[u8]) -> bool {
        if self.effects.externs.is_empty() {
            return false;
        }
        let own = self.effects.externs.get(&(class.to_vec(), method.to_vec()));

        own.or_else(|| self.effects.externs.get(&(class.to_vec(), Vec::new()))) == Some(&true)
    }

    /// Records the call at `at`, which reaches `callee`, and whose parts called what `made` holds past `start`. A
    /// call that `maps` is on a `Routes`, gives one or takes one.
    pub(super) fn ran(&mut self, at: At, maps: bool, callee: u32, start: usize) {
        if let Some((body, law)) = self.effects.pure
            && self.lambdas == 0
        {
            let mut ran = self.effects.made[start..].to_vec();
            ran.push(callee);
            let at = self.effects.owed.unwrap_or(at);
            self.effects.held.push((body, law, at, ran));
        }
        // The standard library builds the routes themselves.
        if self.in_library() {
            self.effects.made.push(callee);

            return;
        }
        if maps {
            self.effects.made.truncate(start);
            self.effects.routed = true;
            self.effects.mapped += 1;

            return;
        }
        self.effects.made.push(callee);
        // A call inside a lambda runs as part of the call that takes the lambda.
        if self.lambdas != 0 {
            return;
        }
        if self.effects.routed {
            let ran = self.effects.made[start..].to_vec();
            self.effects.after.push((self.member, at, ran));
        } else if self.effects.loops != 0 {
            let ran = self.effects.made[start..].to_vec();
            self.effects.looped.push((self.member, at, ran));
        }
    }

    /// Whether the class being checked is the standard library's.
    fn in_library(&self) -> bool {
        let name = self.text(self.declarations.classes[self.class as usize].name);

        name.starts_with(b"Sharp\\")
    }

    /// Whether one of `arguments` is a local that holds a `Routes`.
    pub(super) fn takes_routes(&mut self, arguments: Option<At>) -> bool {
        let written = arguments.map(|list| self.parts(list)).unwrap_or_default();

        written.into_iter().any(|argument| {
            let value = self.parts(argument).last().copied();
            let local = value.and_then(|value| self.read(value));

            local.is_some_and(|local| self.is_routes(self.now.types[local]))
        })
    }

    pub(super) fn enter_loop(&mut self) -> (usize, u32) {
        self.effects.loops += 1;

        (self.effects.looped.len(), self.effects.mapped)
    }

    /// A call written before a route in the same loop runs after it too, on the next turn.
    pub(super) fn leave_loop(&mut self, (calls, mapped): (usize, u32)) {
        self.effects.loops -= 1;
        if self.effects.mapped > mapped {
            let again: Vec<_> = self.effects.looped.drain(calls..).collect();
            self.effects.after.extend(again);
        }
        if self.effects.loops == 0 {
            self.effects.looped.clear();
        }
    }

    /// Says the body being walked may have no effect.
    pub(super) fn hold_pure(&mut self) {
        self.effects.bodies += 1;
        self.effects.pure = Some((self.effects.bodies, false));
    }

    /// Says the law being walked may have no effect and change nothing.
    pub(super) fn hold_law(&mut self) {
        self.effects.bodies += 1;
        self.effects.pure = Some((self.effects.bodies, true));
    }

    /// Records the call a comparison at `at` makes of the operator `called` that `of`'s class declares.
    pub(super) fn compared(&mut self, at: At, of: TypeId, called: &[u8]) {
        let of = self.types.without(of, NULL);
        if self.types.shape(of) != Shape::Class {
            return;
        }
        let called = self.tables.names.intern(called);
        if let Some((member, _)) = self.find(of, called) {
            let start = self.effects.made.len();
            self.ran(at, false, member, start);
        }
    }

    /// Records a write at `at` of what existed before the body.
    pub(super) fn change(&mut self, at: At) {
        if !self.effects.building {
            let start = self.effects.made.len();
            self.ran(at, false, CHANGE, start);
        }
    }

    /// Keeps what the method just walked calls.
    pub(super) fn keep_calls(&mut self, member: u32) {
        self.effects.made.sort_unstable();
        self.effects.made.dedup();
        for &callee in &self.effects.made {
            self.effects.calls.push((member, callee));
        }
    }

    /// Which members reach `sought` through their calls: an effect, which a member declared with one has, or a change.
    fn reaching(&self, sought: u32) -> Vec<bool> {
        let members = self.declarations.members.iter();
        let mut has: Vec<bool> = members.map(|member| sought == EFFECT && member.effect).collect();
        loop {
            let mut more = false;
            for &(caller, callee) in &self.effects.calls {
                if !has[caller as usize] && (callee == sought || has.get(callee as usize) == Some(&true)) {
                    has[caller as usize] = true;
                    more = true;
                }
            }
            if !more {
                return has;
            }
        }
    }

    /// Refuses the first call with an effect of each body that may have none, and the first each method runs after its
    /// routes: the matched route's handler runs once `main` returns, so the call would run before the handler it is
    /// written after.
    pub(super) fn refuse_effects(&mut self) {
        let after = std::mem::take(&mut self.effects.after);
        let held = std::mem::take(&mut self.effects.held);
        if after.is_empty() && held.is_empty() && self.sites.is_empty() {
            return;
        }
        let has = self.reaching(EFFECT);
        let reaches = |has: &[bool], callee: u32| callee == EFFECT || has.get(callee as usize) == Some(&true);
        let changes = self.reaching(CHANGE);
        self.refuse_sites(&has, &changes);
        let mut first: HashMap<u32, (bool, At)> = HashMap::default();
        for (body, law, at, ran) in held {
            let writes = |callee: u32| callee == CHANGE || changes.get(callee as usize) == Some(&true);
            if ran.iter().any(|&callee| reaches(&has, callee) || (law && writes(callee))) {
                let kept = first.entry(body).or_insert((law, at));
                if at.row < kept.1.row {
                    kept.1 = at;
                }
            }
        }
        let mut first: Vec<(u32, (bool, At))> = first.into_iter().collect();
        first.sort_unstable_by_key(|&(body, _)| body);
        for (_, (law, at)) in first {
            self.found(if law { "impure-law" } else { "incompatible-effects" }, at);
        }
        let mut refused = HashSet::default();
        for (method, at, ran) in after {
            if ran.iter().any(|&callee| reaches(&has, callee)) && refused.insert(method) {
                self.found("invalid-effect", at);
            }
        }
    }
}
