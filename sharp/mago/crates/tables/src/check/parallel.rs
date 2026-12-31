//! What the function `parallel().map` and `parallel().filter` run on other threads may not do, spec section 12: have
//! an effect, change what existed before it ran, call what the checker can't see into, or use a value no thread can
//! take. A call gets one error, the first of these it breaks.

use mago_hash::HashSet;
use mago_syntax::cst::NodeKind;

use super::Checker;
use super::effects;
use super::effects::OWN;
use super::effects::Writes;
use super::effects::called;
use super::effects::is_effect;
use super::owned::Origin;
use crate::declarations::At;
use crate::declarations::Sort;
use crate::types::Shape;
use crate::types::TypeId;

/// One call of `parallel().map` or `parallel().filter`.
pub(super) struct Site {
    /// The function it is given.
    at: At,
    /// How many locals there were before it: the ones from there on are its own.
    before: usize,
    /// Whether it is the body of a transaction, which may run again, and no function every core runs.
    again: bool,
    /// Whether it is a lambda written in the call.
    written: bool,
    /// How many calls its body had made before it.
    made: usize,
    pub(super) has_effect: bool,
    pub(super) writes: bool,
    pub(super) unseen: bool,
    pub(super) uncopied: bool,
    /// The calls on what existed before the function, which may change it.
    pub(super) shared: Vec<u32>,
    /// Every call the function makes.
    ran: Vec<u32>,
}

impl Checker<'_> {
    /// Takes the call of `member` on a value of `of` as a site, when `parallel()` runs its function or a transaction
    /// runs its body. Says which: whether the site may run again.
    pub(super) fn parallel_start(&mut self, member: u32, of: TypeId, arguments: Option<At>) -> Option<bool> {
        let found = &self.declarations.members[member as usize];
        let (class, called) = (found.class, found.name);
        let again = match self.text(self.declarations.classes[class as usize].name) {
            b"Sharp\\ParallelList" => false,
            b"Sharp\\Data\\Database" if self.text(called) == b"transaction" => true,
            _ => return None,
        };
        let at = arguments.and_then(|list| self.parts(list).first().copied())?;
        let at = self.parts(at).last().copied().unwrap_or(at);
        let mut site = Site {
            at,
            before: self.locals.len(),
            again,
            written: false,
            made: self.effects.made.len(),
            has_effect: false,
            writes: false,
            unseen: false,
            uncopied: false,
            shared: Vec::new(),
            ran: Vec::new(),
        };
        if !again && self.types.shape(of) == Shape::Class {
            let item = self.types.argument(of, 0);
            site.uncopied = !self.copies(item, &mut HashSet::default());
        }
        self.sites_open.push(site);

        Some(again)
    }

    /// Closes the innermost site, whose function gives `returned` to a `map`.
    pub(super) fn parallel_end(&mut self, returned: Option<TypeId>) {
        let Some(mut site) = self.sites_open.pop() else {
            return;
        };
        site.ran = self.effects.made[site.made.min(self.effects.made.len())..].to_vec();
        if let Some(returned) = returned {
            site.uncopied |= !self.copies(returned, &mut HashSet::default());
        }
        // A function not written in the call is one the checker can't see into, but for a method taken as a value.
        if !site.written {
            if site.ran.is_empty() {
                site.unseen = true;
            } else {
                site.shared.clone_from(&site.ran);
            }
        }
        self.sites.push(site);
    }

    /// Says the lambda being walked is the function of the innermost site, unless that one has one already.
    pub(super) fn parallel_own(&mut self, asynchronous: bool) {
        if let Some(site) = self.sites_open.last_mut()
            && !site.written
        {
            site.written = true;
            site.has_effect |= asynchronous;
        }
    }

    /// Says `at` is assigned, which every core shares unless the function made what is written into.
    pub(super) fn parallel_write(&mut self, at: At) {
        if self.sites_open.is_empty() {
            return;
        }
        match self.read(at) {
            // A name the function declares, a parameter too, is its own to assign.
            Some(local) => {
                for site in &mut self.sites_open {
                    site.writes |= local < site.before;
                }
            }
            None => {
                if let Some(&holder) = self.parts(at).first() {
                    self.parallel_mutate(holder);
                    // Today's check also calls a write into a struct the function didn't make a shared one.
                    let taken = self.of_struct(at)
                        && self.read(holder).is_some_and(|local| self.locals[local].origin != Origin::Made);
                    for site in &mut self.sites_open {
                        site.writes |= taken;
                    }
                }
            }
        }
    }

    /// Says the value at `at` is changed.
    pub(super) fn parallel_mutate(&mut self, at: At) {
        for number in 0..self.sites_open.len() {
            let floor = self.sites_open[number].before;
            let owned = self.owned(at, floor);
            self.sites_open[number].writes |= !owned;
        }
    }

    /// Records a call of `callee` on `receiver`, or on nothing the function has a name for.
    pub(super) fn parallel_call(&mut self, receiver: Option<At>, callee: u32) {
        if self.sites_open.is_empty() {
            return;
        }
        let class = self.declarations.members.get(callee as usize).map(|member| member.class);
        let plain = class.is_some_and(|class| {
            self.outside.contains_key(&class)
                && !self.text(self.declarations.classes[class as usize].name).starts_with(b"Sharp\\")
        });
        for number in 0..self.sites_open.len() {
            let floor = self.sites_open[number].before;
            let again = self.sites_open[number].again;
            let taken =
                receiver.is_none_or(|receiver| !(self.owned(receiver, floor) || again && self.got(receiver, floor)));
            if taken {
                let site = &mut self.sites_open[number];
                site.shared.push(callee);
                site.unseen |= plain && receiver.is_some();
            }
        }
    }

    /// Whether a call inside the locals from `floor` on gave what a write into the value at `at` changes.
    fn got(&mut self, at: At, floor: usize) -> bool {
        let mut root = at;
        while let Some(holder) = self.holder(root) {
            root = holder;
        }

        self.written(at) == Origin::Got && self.read(root).is_none_or(|local| local >= floor)
    }

    /// Says the write at `at` makes a new value from the old one, which counts twice when the body around it runs
    /// again. The standard library keeps its own state right then.
    pub(super) fn counted(&mut self, at: At) {
        let called = self.declarations.classes[self.class as usize].name;
        if self.text(called).starts_with(b"Sharp\\") {
            return;
        }
        for number in 0..self.sites_open.len() {
            let (again, floor) = (self.sites_open[number].again, self.sites_open[number].before);
            if again && !self.owned(at, floor) && !self.got(at, floor) {
                self.found_once("async-shared-state", at);
            }
        }
        let holds = self.written(at);
        if holds != Origin::Got && !self.owned(at, 0) {
            self.effects.counts.push((self.member, at, holds));
        }
    }

    /// Whether a count of `target` could be refused: inside a transaction's body, or by a caller of this one.
    pub(super) fn countable(&mut self, target: At) -> bool {
        self.sites_open.iter().any(|site| site.again) || !self.owned(target, 0)
    }

    /// Whether the value at `value` is made from the place `target` names, itself or through the locals it reads.
    /// `walked` holds the locals read already.
    pub(super) fn made_from(&mut self, value: At, target: At, walked: &mut Vec<usize>) -> bool {
        if self.same(value, target) {
            return true;
        }
        if let Some(local) = self.read(value)
            && !walked.contains(&local)
            && let Some(from) = self.locals[local].from
        {
            walked.push(local);
            if self.made_from(from, target, walked) {
                return true;
            }
        }

        self.parts(value).into_iter().any(|part| self.made_from(part, target, walked))
    }

    pub(super) fn same(&self, one: At, other: At) -> bool {
        let (parts, others) = (self.parts(one), self.parts(other));

        self.kind(one) == self.kind(other)
            && self.name(one) == self.name(other)
            && parts.len() == others.len()
            && parts.into_iter().zip(others).all(|(one, other)| self.same(one, other))
    }

    /// Says the function calls the function value the local `local` holds.
    pub(super) fn parallel_value_call(&mut self, local: usize) {
        for site in &mut self.sites_open {
            site.unseen |= local < site.before;
        }
    }

    /// Says the function reads a value of `value` it did not make: a captured local, or a field of `this`.
    pub(super) fn parallel_read(&mut self, local: Option<usize>, value: TypeId) {
        if self.sites_open.is_empty() {
            return;
        }
        let shared = self.sites_open.iter().any(|site| local.is_none_or(|local| local < site.before));
        if !shared || self.copies(value, &mut HashSet::default()) {
            return;
        }
        for site in &mut self.sites_open {
            site.uncopied |= local.is_none_or(|local| local < site.before);
        }
    }

    /// Whether a thread can take a value of `value`: all but PHP's own objects, and what holds one.
    fn copies(&mut self, value: TypeId, walked: &mut HashSet<u32>) -> bool {
        match self.types.shape(value) {
            Shape::List | Shape::Set | Shape::Map | Shape::Iterable | Shape::Tuple | Shape::Union => {
                let all = self.types.all[value as usize].arguments.clone();

                all.into_iter().all(|one| self.copies(one, walked))
            }
            Shape::Class => {
                let arguments = self.types.all[value as usize].arguments.clone();
                let class = self.types.all[value as usize].key;

                arguments.into_iter().all(|one| self.copies(one, walked)) && self.class_copies(class, walked)
            }
            _ => true,
        }
    }

    fn class_copies(&mut self, class: u32, walked: &mut HashSet<u32>) -> bool {
        let declared = &self.declarations.classes[class as usize];
        let (name, kind, at) = (declared.name, declared.kind, declared.at);
        if !walked.insert(class) || matches!(kind, NodeKind::Interface | NodeKind::Enum) {
            return true;
        }
        if self.outside.contains_key(&class) {
            let name = self.text(name).to_ascii_lowercase();
            let copied: [&[u8]; 5] = [b"bcmath\\number", b"stdclass", b"closure", b"exception", b"error"];

            return name.starts_with(b"sharp\\") || copied.contains(&name.as_slice()) || self.outside_throws(class);
        }
        // An object of an effect class crosses as it is, since the function may not use it.
        if self
            .parts(at)
            .into_iter()
            .any(|part| self.kind(part) == NodeKind::Modifier && self.text(self.name(part)) == b"effect")
        {
            return true;
        }
        let members: Vec<u32> = self.declarations.classes[class as usize].members.values().copied().collect();
        let mut held = true;
        for member in members {
            let found = &self.declarations.members[member as usize];
            if found.sort == Sort::Property && !found.is_static {
                let value = self.value_of(member);
                held &= self.copies(value, walked);
            }
        }
        let instance = self.instance(class);

        held && self.above(instance).into_iter().all(|above| self.copies(above, walked))
    }

    /// Refuses each site for the first thing its function may not do, once `has` says which members reach an effect,
    /// and `writes` which write what was there before them.
    pub(super) fn refuse_sites(&mut self, has: &[bool], writes: &Writes) {
        let walks = if self.sites.iter().any(|site| site.again) { self.walks() } else { effects::Walks::default() };
        for site in std::mem::take(&mut self.sites) {
            if site.again {
                self.refuse_counts(&walks, &site.ran, &site.shared);
                continue;
            }
            let reaches = |all: &[bool], entry: u32| all.get(called(entry).0 as usize) == Some(&true);
            // What the function calls on anything may write what it is given or a static, and what it calls on what
            // was there before may write that too.
            // A write the function makes itself is in `writes` of the site, and here is what it calls.
            let changes = site.ran.iter().any(|&entry| writes.changes(entry | OWN))
                || site.shared.iter().any(|&member| writes.on_shared(member));
            let code = if site.has_effect || site.ran.iter().any(|&entry| is_effect(entry) || reaches(has, entry)) {
                "parallel-effect"
            } else if site.writes || changes {
                "parallel-shared-write"
            } else if site.unseen {
                "parallel-unknown-call"
            } else if site.uncopied {
                "parallel-not-copied"
            } else {
                continue;
            };
            self.found(code, site.at);
        }
    }

    /// Where the locals of the innermost function every core runs start.
    pub(super) fn floor(&self) -> usize {
        self.sites_open.last().map_or(0, |site| site.before)
    }
}
