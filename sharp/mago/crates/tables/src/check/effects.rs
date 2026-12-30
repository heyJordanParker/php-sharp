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
use super::owned::Origin;
use crate::declarations::At;
use crate::types::NULL;
use crate::types::Shape;
use crate::types::TypeId;

/// The callee of a call that has an effect whatever method it reaches, as an `emit` and an `extern` line's `uses` say.
pub(super) const EFFECT: u32 = u32::MAX;

/// The callee a write of what existed before a body stands for.
pub(super) const CHANGE: u32 = u32::MAX - 1;

/// The callee a write of `this` stands for, which changes only what the caller's receiver is.
const CHANGE_THIS: u32 = u32::MAX - 2;

/// The callee a write of a parameter stands for.
const CHANGE_GIVEN: u32 = u32::MAX - 3;

/// What the flags on a callee say of the call: on what it is made, and what it is given. A callee called on `this`, or
/// on an object the caller made, writes its `this` in the caller's `this`, or in nothing from before.
const THIS: u32 = 1 << 30;
pub(super) const OWN: u32 = 1 << 31;
const ON_GIVEN: u32 = 1 << 29;
const TAKES_THIS: u32 = 1 << 28;
const TAKES_GIVEN: u32 = 1 << 27;
pub(super) const TAKES_OTHER: u32 = 1 << 26;
const FLAGS: u32 = THIS | OWN | ON_GIVEN | TAKES_THIS | TAKES_GIVEN | TAKES_OTHER;

/// The member an entry calls, and the flags on the call.
pub(super) fn called(entry: u32) -> (u32, u32) {
    if entry >= CHANGE_GIVEN { (entry, 0) } else { (entry & !FLAGS, entry & FLAGS) }
}

/// Which members write what existed before their call: something else than these two, their `this`, and what they are
/// given.
#[derive(Default)]
pub(super) struct Writes {
    other: Vec<bool>,
    this: Vec<bool>,
    given: Vec<bool>,
}

impl Writes {
    /// Whether running `entry` writes anything that existed before it.
    pub(super) fn changes(&self, entry: u32) -> bool {
        let (callee, flags) = called(entry);
        let is = |all: &[bool]| all.get(callee as usize) == Some(&true);

        matches!(entry, CHANGE | CHANGE_THIS | CHANGE_GIVEN)
            || is(&self.other)
            || (flags & OWN == 0 && is(&self.this))
            || (flags & (TAKES_THIS | TAKES_GIVEN | TAKES_OTHER) != 0 && is(&self.given))
    }

    /// Whether calling `entry` on what was there before writes it, or anything else.
    pub(super) fn on_shared(&self, entry: u32) -> bool {
        let callee = called(entry).0 as usize;
        let is = |all: &[bool]| all.get(callee) == Some(&true);

        is(&self.other) || is(&self.this)
    }
}

/// What holds a body to having no effect.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Held {
    /// It builds a value.
    Builds,
    /// It is a getter, which never writes `this` either.
    Getter,
    /// It is a law, which changes nothing either.
    Law,
    /// It is a `when`, which changes nothing either.
    Condition,
}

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
    /// The number of the body being walked, when it may have no effect, with what holds it to that.
    pub(super) pure: Option<(u32, Held)>,
    /// Whether the body being walked builds an object, which its writes of `this` are part of.
    pub(super) building: bool,
    /// Where a law the class owes is refused, as no line of the file states it.
    pub(super) owed: Option<At>,
    bodies: u32,
    /// The calls of such bodies, with what running each one calls.
    held: Vec<(u32, Held, At, Vec<u32>)>,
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
        if let Some((body, held)) = self.effects.pure
            && self.lambdas == 0
        {
            let mut ran = self.effects.made[start..].to_vec();
            ran.push(callee);
            let at = self.effects.owed.unwrap_or(at);
            self.effects.held.push((body, held, at, ran));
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
    pub(super) fn hold(&mut self, held: Held) {
        self.effects.bodies += 1;
        self.effects.pure = Some((self.effects.bodies, held));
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
            self.ran(at, false, member | TAKES_OTHER, start);
        }
    }

    /// Records a write at `at` into the value there.
    pub(super) fn change(&mut self, at: At) {
        if self.owned(at, 0) {
            return;
        }
        let callee = match self.written(at) {
            // A constructor's writes of `this` are how it builds it.
            Origin::This if self.effects.building => return,
            Origin::This => CHANGE_THIS,
            Origin::Given => CHANGE_GIVEN,
            Origin::Made | Origin::Other => CHANGE,
        };
        let start = self.effects.made.len();
        self.ran(at, false, callee, start);
    }

    /// What a call is made on, for what its writes of `this` change.
    pub(super) fn receiver_kind(&mut self, receiver: Option<At>) -> u32 {
        let Some(receiver) = receiver else {
            return 0;
        };
        match self.written(receiver) {
            Origin::This if self.effects.building => OWN,
            Origin::This => THIS,
            _ if self.owned(receiver, 0) => OWN,
            Origin::Given => ON_GIVEN,
            Origin::Made | Origin::Other => 0,
        }
    }

    /// What a call is given, for what its writes of its parameters change.
    pub(super) fn takes(&mut self, arguments: Option<At>) -> u32 {
        let Some(arguments) = arguments else {
            return 0;
        };
        // Inside a function every core runs, what was there before the function is not its own.
        let floor = self.floor();
        let mut takes = 0;
        for argument in self.parts(arguments) {
            let Some(&value) = self.parts(argument).last() else {
                continue;
            };
            if !self.gives(value, floor) {
                continue;
            }
            takes |= match self.origin(value) {
                Origin::This if self.effects.building => 0,
                Origin::This => TAKES_THIS,
                Origin::Given => TAKES_GIVEN,
                Origin::Made | Origin::Other => TAKES_OTHER,
            };
        }

        takes
    }

    /// Keeps what the method just walked calls.
    pub(super) fn keep_calls(&mut self, member: u32) {
        self.effects.made.sort_unstable();
        self.effects.made.dedup();
        for &callee in &self.effects.made {
            self.effects.calls.push((member, callee));
        }
    }

    /// Which members have an effect: one declared with it, or one that calls what has one.
    fn reaching_effect(&self) -> Vec<bool> {
        let mut has: Vec<bool> = self.declarations.members.iter().map(|member| member.effect).collect();
        loop {
            let mut more = false;
            for &(caller, entry) in &self.effects.calls {
                if !has[caller as usize] && (entry == EFFECT || has.get(called(entry).0 as usize) == Some(&true)) {
                    has[caller as usize] = true;
                    more = true;
                }
            }
            if !more {
                return has;
            }
        }
    }

    /// Which members write what existed before their call, and what of it.
    fn reaching_change(&self) -> Writes {
        let count = self.declarations.members.len();
        let mut writes = Writes { other: vec![false; count], this: vec![false; count], given: vec![false; count] };
        loop {
            let mut more = false;
            for &(caller, entry) in &self.effects.calls {
                let caller = caller as usize;
                let (reached, flags) = called(entry);
                let is = |all: &[bool]| all.get(reached as usize) == Some(&true);
                let (other, this, given) = (is(&writes.other), is(&writes.this), is(&writes.given));
                let gives_other = entry == CHANGE
                    || other
                    || (flags & (THIS | OWN | ON_GIVEN) == 0 && this)
                    || (flags & TAKES_OTHER != 0 && given);
                let gives_this =
                    entry == CHANGE_THIS || (flags & THIS != 0 && this) || (flags & TAKES_THIS != 0 && given);
                let gives_given =
                    entry == CHANGE_GIVEN || (flags & ON_GIVEN != 0 && this) || (flags & TAKES_GIVEN != 0 && given);
                for (all, gives) in
                    [(&mut writes.other, gives_other), (&mut writes.this, gives_this), (&mut writes.given, gives_given)]
                {
                    more |= gives && !all[caller];
                    all[caller] |= gives;
                }
            }
            if !more {
                return writes;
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
        let has = self.reaching_effect();
        let writes = self.reaching_change();
        self.refuse_sites(&has, &writes);
        let effect = |entry: u32| entry == EFFECT || has.get(called(entry).0 as usize) == Some(&true);
        let mut first: HashMap<(u32, &'static str), At> = HashMap::default();
        for (body, holds, at, ran) in held {
            // A getter never writes `this`, and may change what else it is given.
            let writes_this = |entry: u32| {
                let (callee, flags) = called(entry);
                let is = |all: &[bool]| all.get(callee as usize) == Some(&true);

                entry == CHANGE_THIS
                    || (flags & THIS != 0 && is(&writes.this))
                    || (flags & TAKES_THIS != 0 && is(&writes.given))
            };
            let code = if ran.iter().any(|&entry| effect(entry)) {
                Some(match holds {
                    Held::Builds | Held::Getter => "incompatible-effects",
                    Held::Law => "impure-law",
                    Held::Condition => "invalid-condition",
                })
            } else {
                None
            };
            let changed = match holds {
                Held::Builds => None,
                Held::Getter => ran.iter().any(|&entry| writes_this(entry)).then_some("getter-writes-this"),
                Held::Law => ran.iter().any(|&entry| writes.changes(entry)).then_some("impure-law"),
                Held::Condition => ran.iter().any(|&entry| writes.changes(entry)).then_some("invalid-condition"),
            };
            for code in [code, changed].into_iter().flatten() {
                let kept = first.entry((body, code)).or_insert(at);
                if at.row < kept.row {
                    *kept = at;
                }
            }
        }
        let mut first: Vec<((u32, &'static str), At)> = first.into_iter().collect();
        first.sort_unstable_by_key(|&(key, _)| key);
        for ((_, code), at) in first {
            self.found(code, at);
        }
        let mut refused = HashSet::default();
        for (method, at, ran) in after {
            if ran.iter().any(|&entry| effect(entry)) && refused.insert(method) {
                self.found("invalid-effect", at);
            }
        }
    }
}
