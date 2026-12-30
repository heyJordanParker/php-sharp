//! What the function `parallel().map` and `parallel().filter` run on other threads may not do, spec section 12: have
//! an effect, change what existed before it ran, call what the checker can't see into, or use a value no thread can
//! take. A call gets one error, the first of these it breaks.

use mago_hash::HashSet;
use mago_syntax::cst::NodeKind;

use super::Checker;
use super::effects::CHANGE;
use super::effects::EFFECT;
use crate::declarations::At;
use crate::declarations::Sort;
use crate::types::Shape;
use crate::types::TypeId;

/// One call of `parallel().map` or `parallel().filter`.
pub(super) struct Site {
    /// The function it is given.
    at: At,
    /// How many locals there were before it, and where those of its own start.
    before: usize,
    own: usize,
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
    /// Takes the call of `member` of `class` on a value of `of` as a site, when `parallel()` runs its function.
    pub(super) fn parallel_start(&mut self, member: u32, of: TypeId, arguments: Option<At>) -> bool {
        let class = self.declarations.members[member as usize].class;
        if self.text(self.declarations.classes[class as usize].name) != b"Sharp\\ParallelList" {
            return false;
        }
        let Some(at) = arguments.and_then(|list| self.parts(list).first().copied()) else {
            return false;
        };
        let at = self.parts(at).last().copied().unwrap_or(at);
        let mut site = Site {
            at,
            before: self.locals.len(),
            own: usize::MAX,
            made: self.effects.made.len(),
            has_effect: false,
            writes: false,
            unseen: false,
            uncopied: false,
            shared: Vec::new(),
            ran: Vec::new(),
        };
        if self.types.shape(of) == Shape::Class {
            let item = self.types.argument(of, 0);
            site.uncopied = !self.copies(item, &mut HashSet::default());
        }
        self.sites_open.push(site);

        true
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
        if site.own == usize::MAX {
            if site.ran.is_empty() {
                site.unseen = true;
            } else {
                site.shared.clone_from(&site.ran);
            }
        }
        self.sites.push(site);
    }

    /// Says the lambda being walked has declared its parameters, so the locals it declares from here are its own.
    pub(super) fn parallel_own(&mut self, asynchronous: bool) {
        let count = self.locals.len();
        if let Some(site) = self.sites_open.last_mut()
            && site.own == usize::MAX
        {
            site.own = count;
            site.has_effect |= asynchronous;
        }
    }

    /// Whether the local `local` existed before the function of a site did, or is one of its parameters.
    fn shared_local(site: &Site, local: usize) -> bool {
        site.own == usize::MAX || local < site.own
    }

    /// The local at the root of the property or element `at` names.
    fn root(&mut self, mut at: At) -> Option<usize> {
        while matches!(
            self.kind(at),
            NodeKind::ArrayAccess | NodeKind::ArrayAppend | NodeKind::PropertyAccess | NodeKind::NullSafePropertyAccess
        ) {
            at = *self.parts(at).first()?;
        }

        self.read(at)
    }

    /// Says `at` writes what it names, which every core shares unless the function made it.
    pub(super) fn parallel_write(&mut self, at: At) {
        if self.sites_open.is_empty() {
            return;
        }
        let root = self.root(at);
        for site in &mut self.sites_open {
            // A parameter is an element of the list, but assigning its name changes nothing outside.
            site.writes |= root.is_none_or(|local| Self::shared_local(site, local));
        }
    }

    /// Records a call of `callee` on `receiver`, or on nothing the function has a name for.
    pub(super) fn parallel_call(&mut self, receiver: Option<At>, callee: u32) {
        if self.sites_open.is_empty() {
            return;
        }
        let root = receiver.and_then(|receiver| self.root(receiver));
        let class = self.declarations.members.get(callee as usize).map(|member| member.class);
        let plain = class.is_some_and(|class| {
            self.outside.contains_key(&class)
                && !self.text(self.declarations.classes[class as usize].name).starts_with(b"Sharp\\")
        });
        for site in &mut self.sites_open {
            if root.is_none_or(|local| Self::shared_local(site, local)) {
                site.shared.push(callee);
                site.unseen |= plain && root.is_some();
            }
        }
    }

    /// Says the function calls the function value the local `local` holds.
    pub(super) fn parallel_value_call(&mut self, local: usize) {
        for site in &mut self.sites_open {
            site.unseen |= Self::shared_local(site, local);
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
        let held = members.into_iter().all(|member| {
            let found = &self.declarations.members[member as usize];
            if found.sort != Sort::Property || found.is_static {
                return true;
            }
            let value = self.value_of(member);

            self.copies(value, walked)
        });
        let instance = self.instance(class);

        held && self.above(instance).into_iter().all(|above| self.copies(above, walked))
    }

    /// Refuses each site for the first thing its function may not do, once `has` and `changes` say which members
    /// reach an effect and a change.
    pub(super) fn refuse_sites(&mut self, has: &[bool], changes: &[bool]) {
        for site in std::mem::take(&mut self.sites) {
            let reaches =
                |all: &[bool], sought: u32, callee: u32| callee == sought || all.get(callee as usize) == Some(&true);
            let code = if site.has_effect || site.ran.iter().any(|&one| reaches(has, EFFECT, one)) {
                "parallel-effect"
            } else if site.writes || site.shared.iter().any(|&one| reaches(changes, CHANGE, one)) {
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
}
