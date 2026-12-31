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
use crate::Name;
use crate::declarations::At;
use crate::declarations::Sort;
use crate::types::NULL;
use crate::types::Shape;
use crate::types::TypeId;

/// The callee of a call that has an effect whatever method it reaches, as an `emit` and an `extern` line's `uses` say.
const EFFECT: u32 = 1 << 24;

/// Whether `entry` is a call of what only has the effects of one of the lists in [`Effects::given`].
pub(super) fn is_effect(entry: u32) -> bool {
    (EFFECT..TAKES_OTHER).contains(&entry)
}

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

/// A call of a body that may have no effect, with where what it runs ends in [`Effects::ran`].
struct HeldCall {
    body: u32,
    holds: Held,
    at: At,
    end: u32,
}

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

/// What each member calls, and each count it makes with what holds it.
#[derive(Default)]
pub(super) struct Walks {
    calls: HashMap<u32, Vec<u32>>,
    counts: HashMap<u32, Vec<(At, Origin)>>,
}

/// What holds a body to having no effect.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Held {
    /// It overrides a declaration, which allows only some effects.
    Declared,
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
    /// The methods each comparison with a text they compute calls, and the row that compares.
    pub(super) fixed: Vec<(Vec<u32>, At, &'static str)>,
    /// Each write that makes a new value from the old one in what existed before the method, with what holds it.
    pub(super) counts: Vec<(u32, At, Origin)>,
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
    externs: HashMap<(Vec<u8>, Vec<u8>), Vec<u32>>,
    /// Each list of effects a call has of its own, which an entry names by its place. An effect is its class.
    given: Vec<Vec<u32>>,
    /// What each body that overrides a declaration may have, one list for each it overrides.
    allowed: HashMap<u32, Vec<Vec<u32>>>,
    /// The effects each called member is declared with.
    declared: HashMap<u32, Vec<u32>>,
    /// Whether each class asked about is an effect.
    effect_classes: HashMap<u32, bool>,
    /// The effect of the standard library each short name asked about names.
    standard: HashMap<Name, Option<u32>>,
    /// The number of the body being walked, when it may have no effect, with what holds it to that.
    pub(super) pure: Option<(u32, Held)>,
    /// Whether the body being walked builds an object, which its writes of `this` are part of.
    pub(super) building: bool,
    /// Where a law the class owes is refused, as no line of the file states it.
    pub(super) owed: Option<At>,
    bodies: u32,
    /// The calls of such bodies, with what running each one calls.
    held: Vec<HeldCall>,
    /// What each of them runs, one after another.
    ran: Vec<u32>,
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
                let mut gives = Vec::new();
                for one in self.parts(uses) {
                    let effect = self.name(one);
                    if self.text(effect) != b"none" {
                        gives.push(self.effect_named(effect, one));
                    }
                }
                let Some(target) = self.child(at, NodeKind::Identifier) else {
                    continue;
                };
                let full = self.text(self.name(target)).to_vec();
                // The line names its target as written, and its method follows the last dot or the type parameters.
                let written = self.text(self.name(at));
                let written = written.strip_prefix(b"event ").unwrap_or(written);
                let method = self.child(at, NodeKind::LocalIdentifier).map(|one| self.text(self.name(one)));
                let dotted = written.iter().rposition(|&byte| byte == b'.').map(|dot| &written[dot + 1..]);
                let method = method.or(dotted).unwrap_or_default().to_vec();
                self.effects.externs.insert((full, method), gives);
            }
        }
    }

    /// The entry of the effects an `extern` line gives the method `method` of `class`, if it gives any: the method's
    /// own line says, and else the line of the whole class.
    pub(super) fn externed(&mut self, class: Name, method: &[u8]) -> Option<u32> {
        if self.effects.externs.is_empty() {
            return None;
        }
        let class = self.text(class).to_vec();
        let own = self.effects.externs.get(&(class.clone(), method.to_vec()));
        let effects = own.or_else(|| self.effects.externs.get(&(class, Vec::new())))?.clone();

        (!effects.is_empty()).then(|| self.effect_entry(effects))
    }

    /// The entry of a call that has `effects`.
    pub(super) fn effect_entry(&mut self, effects: Vec<u32>) -> u32 {
        let place = self.effects.given.iter().position(|one| *one == effects).unwrap_or_else(|| {
            self.effects.given.push(effects);
            self.effects.given.len() - 1
        });

        EFFECT + place as u32
    }

    /// Holds the method `called` of `class` to what each declaration it overrides allows: the effects its `uses`
    /// lists, and the abstract effect it is written in, spec section 29.
    pub(super) fn hold_to_declarations(&mut self, class: u32, called: Name) {
        let mut allowed = Vec::new();
        let effect_class = self.is_effect_class(class);
        for above in self.ancestors(class) {
            let Some(&member) = self.declarations.classes[above as usize].members.get(&called) else {
                continue;
            };
            let at = self.declarations.members[member as usize].at;
            if at.file as usize >= self.tables.files.len() {
                continue;
            }
            let body =
                self.child(at, NodeKind::MethodBody).and_then(|body| self.child(body, NodeKind::MethodAbstractBody));
            let attributes = self.declarations.members[member as usize].attributes().to_vec();
            if body.is_none() || self.has_attribute(&attributes, b"AcceptsAnyEffect") {
                continue;
            }
            let mut uses = self.listed(member);
            if self.is_effect_class(above) && self.modified(self.declarations.classes[above as usize].at, b"abstract") {
                if effect_class {
                    continue;
                }
                uses.push(above);
            }
            allowed.push(uses);
        }
        if allowed.is_empty() {
            return;
        }
        if self.effects.pure.is_none() {
            self.hold(Held::Declared);
        }
        if let Some((body, _)) = self.effects.pure {
            self.effects.allowed.insert(body, allowed);
        }
    }

    /// Whether `class` is written `effect`, or extends or implements a class that is.
    /// Every class and interface above `class`.
    pub(super) fn ancestors(&mut self, class: u32) -> Vec<u32> {
        // Reading a class's hints again here checks no expression again.
        let counted = (self.report.unknown, self.report.why.clone());
        let mut found: Vec<u32> = Vec::new();
        let mut next = vec![class];
        while let Some(below) = next.pop() {
            for hint in self.declarations.classes[below as usize].above.clone() {
                let above = self.hint(hint, below, u32::MAX);
                if self.types.shape(above) != Shape::Class {
                    continue;
                }
                let above = self.types.all[above as usize].key;
                if !found.contains(&above) {
                    found.push(above);
                    next.push(above);
                }
            }
        }
        (self.report.unknown, self.report.why) = counted;

        found
    }

    pub(super) fn is_effect_class(&mut self, class: u32) -> bool {
        if let Some(&known) = self.effects.effect_classes.get(&class) {
            return known;
        }
        // A class above itself stops here.
        self.effects.effect_classes.insert(class, false);
        let counted = (self.report.unknown, self.report.why.clone());
        let found = self.written_effect(class);
        (self.report.unknown, self.report.why) = counted;
        self.effects.effect_classes.insert(class, found);

        found
    }

    fn written_effect(&mut self, class: u32) -> bool {
        let at = self.declarations.classes[class as usize].at;
        if at.file as usize >= self.tables.files.len() {
            return false;
        }
        if self.modified(at, b"effect") {
            return true;
        }
        let instance = self.instance(class);

        self.above(instance).into_iter().any(|above| {
            self.types.shape(above) == Shape::Class && self.is_effect_class(self.types.all[above as usize].key)
        })
    }

    /// The effect written `called` at `at`: its class, and else one nothing allows.
    pub(super) fn effect_named(&mut self, called: Name, at: At) -> u32 {
        self.class_named(called, at).or_else(|| self.standard_effect(called)).unwrap_or(u32::MAX)
    }

    /// The effect of the standard library called `called`, which a file names without importing it from whichever of
    /// its namespaces holds it, spec section 29.
    pub(super) fn standard_effect(&mut self, called: Name) -> Option<u32> {
        if let Some(&known) = self.effects.standard.get(&called) {
            return known;
        }
        let found = self.standard_search(called);
        self.effects.standard.insert(called, found);

        found
    }

    fn standard_search(&mut self, called: Name) -> Option<u32> {
        let short = self.text(called).to_vec();
        (1..self.declarations.classes.len() as u32).find(|&class| {
            let full = self.text(self.declarations.classes[class as usize].name);

            full.starts_with(b"Sharp\\")
                && full.rsplit(|&byte| byte == b'\\').next() == Some(short.as_slice())
                && self.declares_effect(class)
        })
    }

    /// The effects the `uses` of `member` lists.
    fn listed(&mut self, member: u32) -> Vec<u32> {
        let written = self.declarations.uses.get(&member).cloned().unwrap_or_default();

        written.into_iter().map(|one| self.effect_named(self.name(one), one)).collect()
    }

    /// Notes what each called member is declared with: its `uses`, and its class when that is an effect.
    pub(super) fn declare_effects(&mut self) {
        let of_values = self.values.sources.iter().flat_map(|calls| calls.iter().copied());
        let entries = self.effects.calls.iter().map(|&(_, entry)| entry).chain(of_values);
        let mut called: Vec<u32> = entries.map(|entry| called(entry).0).collect();
        called.sort_unstable();
        called.dedup();
        for member in called {
            if member as usize >= self.declarations.members.len() {
                continue;
            }
            let mut declared = self.listed(member);
            let one = &self.declarations.members[member as usize];
            let (class, held) = (one.class, one.sort == Sort::Method && !one.is_static);
            if held && class != 0 && self.is_effect_class(class) {
                declared.push(class);
            }
            if !declared.is_empty() {
                self.effects.declared.insert(member, declared);
            }
        }
    }

    /// The effects each member has, of those a call of it can tell apart.
    fn reaching_effects(&self) -> HashMap<u32, HashSet<u32>> {
        let mut reached: HashMap<u32, HashSet<u32>> = HashMap::default();
        loop {
            let mut more = false;
            for &(caller, entry) in &self.effects.calls {
                let found = self.effects_of(entry, &reached);
                if !found.is_empty() {
                    let all = reached.entry(caller).or_default();
                    let before = all.len();
                    all.extend(found);
                    more |= all.len() != before;
                }
            }
            if !more {
                return reached;
            }
        }
    }

    /// The effects running `entry` has.
    pub(super) fn effects_of(&self, entry: u32, reached: &HashMap<u32, HashSet<u32>>) -> Vec<u32> {
        if is_effect(entry) {
            return self.effects.given[(entry - EFFECT) as usize].clone();
        }
        let member = called(entry).0;
        let declared = self.effects.declared.get(&member).into_iter().flatten();

        declared.chain(reached.get(&member).into_iter().flatten()).copied().collect()
    }

    /// Whether the effect `effect`, or a class above it, is one of `allowed`.
    pub(super) fn covered(&mut self, effect: u32, allowed: &[u32]) -> bool {
        if allowed.contains(&effect) {
            return true;
        }
        if effect as usize >= self.declarations.classes.len() {
            return false;
        }
        let instance = self.instance(effect);

        self.above(instance).into_iter().any(|above| {
            self.types.shape(above) == Shape::Class && self.covered(self.types.all[above as usize].key, allowed)
        })
    }

    /// Refuses the first call of each overriding body that has an effect a declaration it overrides does not allow.
    fn refuse_overrides(&mut self, held: &[HeldCall], pool: &[u32], reached: &HashMap<u32, HashSet<u32>>) {
        let allowed = std::mem::take(&mut self.effects.allowed);
        let mut first: HashMap<u32, At> = HashMap::default();
        let mut start = 0;
        for one in held {
            let (body, at) = (&one.body, one.at);
            let ran = &pool[start..one.end as usize];
            start = one.end as usize;
            let Some(lists) = allowed.get(body) else {
                continue;
            };
            let mut found = ran.iter().flat_map(|&entry| self.effects_of(entry, reached)).collect::<HashSet<u32>>();
            found.retain(|&effect| lists.iter().any(|list| !self.covered(effect, list)));
            let outside = !found.is_empty();
            if outside {
                let kept = first.entry(*body).or_insert(at);
                if at.row < kept.row {
                    *kept = at;
                }
            }
        }
        let mut first: Vec<(u32, At)> = first.into_iter().collect();
        first.sort_unstable_by_key(|&(body, _)| body);
        for (_, at) in first {
            self.found("incompatible-effects", at);
        }
    }

    /// Records the call at `at`, which reaches `callee`, and whose parts called what `made` holds past `start`. A
    /// call that `maps` is on a `Routes`, gives one or takes one.
    pub(super) fn ran(&mut self, at: At, maps: bool, callee: u32, start: usize) {
        if let Some((body, held)) = self.effects.pure
            && self.lambdas == 0
        {
            self.effects.ran.extend_from_slice(&self.effects.made[start..]);
            self.effects.ran.push(callee);
            let at = self.effects.owed.unwrap_or(at);
            let end = self.effects.ran.len() as u32;
            self.effects.held.push(HeldCall { body, holds: held, at, end });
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
            Origin::Made | Origin::Other | Origin::Got => CHANGE,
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
            Origin::Made | Origin::Other | Origin::Got => 0,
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
                Origin::Made | Origin::Other | Origin::Got => TAKES_OTHER,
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

    /// What each member calls and counts, which each transaction's body is walked through.
    pub(super) fn walks(&self) -> Walks {
        let mut walks = Walks::default();
        for &(caller, entry) in &self.effects.calls {
            walks.calls.entry(caller).or_default().push(entry);
        }
        for &(member, at, holds) in &self.effects.counts {
            walks.counts.entry(member).or_default().push((at, holds));
        }

        walks
    }

    /// Refuses each count the body of a transaction reaches through what it calls: `ran` is every call it makes, and
    /// `shared` those on what existed before it.
    pub(super) fn refuse_counts(&mut self, walks: &Walks, ran: &[u32], shared: &[u32]) {
        let mut next: Vec<(u32, bool, bool)> = ran
            .iter()
            .map(|&entry| {
                let (member, flags) = called(entry);
                let given = flags & (TAKES_THIS | TAKES_GIVEN | TAKES_OTHER) != 0;

                (member, shared.iter().any(|&one| called(one).0 == member), given)
            })
            .collect();
        let mut walked = HashSet::default();
        let mut found = Vec::new();
        while let Some(one @ (member, this, given)) = next.pop() {
            if !walked.insert(one) {
                continue;
            }
            let reached = walks.counts.get(&member).into_iter().flatten().filter(|&&(_, holds)| match holds {
                Origin::This => this,
                Origin::Given => given,
                Origin::Made | Origin::Got | Origin::Other => true,
            });
            found.extend(reached.map(|&(at, _)| at));
            for &entry in walks.calls.get(&member).into_iter().flatten() {
                let (callee, flags) = called(entry);
                let this = if flags & OWN != 0 {
                    false
                } else if flags & THIS != 0 {
                    this
                } else if flags & ON_GIVEN != 0 {
                    given
                } else {
                    true
                };
                let given = (flags & TAKES_THIS != 0 && this)
                    || (flags & TAKES_GIVEN != 0 && given)
                    || flags & TAKES_OTHER != 0;
                next.push((callee, this, given));
            }
        }
        for at in found {
            self.found_once("async-shared-state", at);
        }
    }

    /// Which members have an effect: one declared with it, or one that calls what has one.
    fn reaching_effect(&self) -> Vec<bool> {
        let mut has: Vec<bool> = self.declarations.members.iter().map(|member| member.effect).collect();
        for (&member, declared) in &self.effects.declared {
            has[member as usize] |= !declared.is_empty();
        }
        loop {
            let mut more = false;
            for &(caller, entry) in &self.effects.calls {
                if !has[caller as usize] && (is_effect(entry) || has.get(called(entry).0 as usize) == Some(&true)) {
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
        let counted = (self.report.unknown, self.report.why.clone());
        self.judge_effects();
        (self.report.unknown, self.report.why) = counted;
    }

    fn judge_effects(&mut self) {
        let after = std::mem::take(&mut self.effects.after);
        let held = std::mem::take(&mut self.effects.held);
        let pool = std::mem::take(&mut self.effects.ran);
        if after.is_empty() && held.is_empty() && self.sites.is_empty() && !self.holds_any() {
            return;
        }
        self.declare_effects();
        let has = self.reaching_effect();
        let writes = self.reaching_change();
        self.refuse_sites(&has, &writes);
        let effect = |entry: u32| is_effect(entry) || has.get(called(entry).0 as usize) == Some(&true);
        if !self.effects.allowed.is_empty() || self.holds_any() {
            let reached = self.reaching_effects();
            self.refuse_overrides(&held, &pool, &reached);
            self.refuse_values(&reached);
        }
        let mut first: HashMap<(u32, &'static str), At> = HashMap::default();
        let mut start = 0;
        for HeldCall { body, holds, at, end } in held {
            let ran = &pool[start..end as usize];
            start = end as usize;
            // A getter never writes `this`, and may change what else it is given.
            let writes_this = |entry: u32| {
                let (callee, flags) = called(entry);
                let is = |all: &[bool]| all.get(callee as usize) == Some(&true);

                entry == CHANGE_THIS
                    || (flags & THIS != 0 && is(&writes.this))
                    || (flags & TAKES_THIS != 0 && is(&writes.given))
            };
            let code = if holds != Held::Declared && ran.iter().any(|&entry| effect(entry)) {
                Some(match holds {
                    Held::Declared | Held::Builds | Held::Getter => "incompatible-effects",
                    Held::Law => "impure-law",
                    Held::Condition => "invalid-condition",
                })
            } else {
                None
            };
            let changed = match holds {
                Held::Declared | Held::Builds => None,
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
        for (callees, at, code) in std::mem::take(&mut self.effects.fixed) {
            if callees.iter().all(|&member| has.get(member as usize) != Some(&true)) {
                self.found_once(code, at);
            }
        }
        let mut refused = HashSet::default();
        for (method, at, ran) in after {
            if ran.iter().any(|&entry| effect(entry)) && refused.insert(method) {
                self.found("invalid-effect", at);
            }
        }
    }
}
