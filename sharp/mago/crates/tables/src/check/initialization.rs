//! A property that starts with a value and may end its object's creation without one.

use mago_syntax::cst::NodeKind;

use crate::Name;
use crate::declarations::At;
use crate::declarations::Sort;

use super::Checker;

/// The properties assigned on every path that reaches a point, or none when no path reaches it.
type Assigned = Option<Vec<Name>>;

/// What both of two paths assign. A path that never arrives asks nothing of the other.
fn meet(left: Assigned, right: Assigned) -> Assigned {
    match (left, right) {
        (None, assigned) | (assigned, None) => assigned,
        (Some(mut left), Some(right)) => {
            left.retain(|one| right.contains(one));

            Some(left)
        }
    }
}

impl Checker<'_> {
    /// Refuses each property of a class or a struct of the project that nothing gives a value: no initial one, and no
    /// constructor on every path.
    pub(super) fn uninitialized_properties(&mut self) {
        for class in 1..self.declarations.classes.len() as u32 {
            let row = &self.declarations.classes[class as usize];
            let (kind, at) = (row.kind, row.at);
            if !matches!(kind, NodeKind::Class | NodeKind::Struct)
                || at.file as usize >= self.tables.files.len()
                || self.library(at.file)
            {
                continue;
            }
            let mut classes = self.parents(class);
            classes.insert(0, class);
            let mut assigned = Vec::new();
            for &one in &classes {
                assigned.extend(self.set_by_a_constructor(one));
            }
            let mut inherited = false;
            for &one in &classes {
                for (name, member) in self.properties_of(one) {
                    if assigned.contains(&name) || !self.starts_empty(class, one, member) {
                        continue;
                    }
                    if one == class {
                        let written = self.declarations.members[member as usize].at;
                        let named = self
                            .parts(written)
                            .first()
                            .and_then(|&property| self.named_property(property))
                            .unwrap_or(written);
                        self.found("uninitialized-property", named);
                    } else {
                        inherited = true;
                    }
                }
            }
            if inherited {
                self.found("uninitialized-property", at);
            }
        }
    }

    /// The row that names the property `written`.
    pub(super) fn named_property(&self, written: At) -> Option<At> {
        if let Some(named) = self.child(written, NodeKind::DirectVariable) {
            return Some(named);
        }
        let item = self.child(written, NodeKind::PropertyItem)?;
        let one = *self.parts(item).first()?;

        self.child(one, NodeKind::DirectVariable)
    }

    /// Whether `member`, a property `declaring` declares, is one a constructor of `class` has to give its value.
    fn starts_empty(&self, class: u32, declaring: u32, member: u32) -> bool {
        let property = &self.declarations.members[member as usize];
        let (sort, is_static, at) = (property.sort, property.is_static, property.at);
        if sort != Sort::Property
            || is_static
            || at.file as usize >= self.tables.files.len()
            || self.kind(at) != NodeKind::Property
        {
            return false;
        }
        let Some(written) = self.parts(at).first().copied() else {
            return false;
        };
        if self.kind(written) == NodeKind::ComputedProperty
            || self.modified(written, b"late")
            || self.modified(written, b"abstract")
            || self.modified(written, b"extern")
        {
            return false;
        }
        let valued = self
            .child(written, NodeKind::PropertyItem)
            .is_some_and(|item| self.child(item, NodeKind::PropertyConcreteItem).is_some());
        let hooks = self.child(written, NodeKind::PropertyHookList);
        let mut init = false;
        let mut set = false;
        if let Some(hooks) = hooks {
            // A value written after the hooks is the initial one.
            if self.parts(written).last() != Some(&hooks) {
                return false;
            }
            // A property whose every accessor has a body stores nothing.
            let stored = self.parts(hooks).into_iter().any(|hook| {
                self.child(hook, NodeKind::PropertyHookBody)
                    .is_none_or(|body| self.child(body, NodeKind::PropertyHookAbstractBody).is_some())
            });
            if !stored {
                return false;
            }
            for hook in self.parts(hooks) {
                let called = self.child(hook, NodeKind::LocalIdentifier).map(|one| self.text(self.name(one)));
                init |= called == Some(b"init");
                set |= called == Some(b"set");
            }
        }
        if valued || self.must_set(declaring, member) {
            return false;
        }
        let get_only = hooks.is_some() && !init && !set;
        let set_later = !get_only && !init;

        get_only || set_later || self.declarations.classes[class as usize].kind == NodeKind::Struct
    }

    /// What some constructor of `class` assigns on every path.
    fn set_by_a_constructor(&mut self, class: u32) -> Vec<Name> {
        let at = self.declarations.classes[class as usize].at;
        if at.file as usize >= self.tables.files.len() {
            return Vec::new();
        }
        let short = self.short_name(self.declarations.classes[class as usize].name);
        let mut all = Vec::new();
        for part in self.parts(at) {
            let constructs = self.kind(part) == NodeKind::NamedConstructor
                || self.kind(part) == NodeKind::Method
                    && self.child(part, NodeKind::LocalIdentifier).is_some_and(|one| self.name(one) == short);
            if !constructs {
                continue;
            }
            let Some(body) = self
                .child(part, NodeKind::MethodBody)
                .and_then(|body| self.parts(body).first().copied())
                .or_else(|| self.child(part, NodeKind::Block))
            else {
                continue;
            };
            let mut returned = None;
            let end = self.set_after(body, Some(Vec::new()), &mut returned);
            all.extend(meet(end, returned).unwrap_or_default());
        }

        all
    }

    /// What is assigned once `at` is done, from what `assigned` holds before it. A `return` adds what it had to
    /// `returned`.
    fn set_after(&mut self, at: At, mut assigned: Assigned, returned: &mut Assigned) -> Assigned {
        assigned.as_ref()?;
        let parts = self.parts(at);
        match self.kind(at) {
            NodeKind::Throw => None,
            NodeKind::Return => {
                for part in parts {
                    assigned = self.set_after(part, assigned, returned);
                }
                *returned = meet(returned.take(), assigned);

                None
            }
            NodeKind::Block | NodeKind::ExpressionStatement | NodeKind::Parenthesized => {
                parts.into_iter().fold(assigned, |assigned, part| self.set_after(part, assigned, returned))
            }
            NodeKind::Assignment if parts.len() == 3 && self.text(self.name(parts[1])) == b"=" => {
                let mut assigned = self.set_after(parts[2], assigned, returned);
                if let (Some(all), Some(named)) = (&mut assigned, self.assigned_property(parts[0])) {
                    all.push(named);
                }

                assigned
            }
            NodeKind::If => {
                let Some(body) = self.child(at, NodeKind::IfBody).and_then(|body| self.parts(body).first().copied())
                else {
                    return assigned;
                };
                let mut arms = None;
                let mut otherwise = assigned.clone();
                for (number, part) in self.parts(body).into_iter().enumerate() {
                    match self.kind(part) {
                        NodeKind::IfStatementBodyElseClause => {
                            for one in self.parts(part) {
                                otherwise = self.set_after(one, assigned.clone(), returned);
                            }
                        }
                        NodeKind::IfStatementBodyElseIfClause => {
                            if let Some(&one) = self.parts(part).last() {
                                let arm = self.set_after(one, assigned.clone(), returned);
                                arms = meet(arms, arm);
                            }
                        }
                        _ if number == 0 => {
                            let arm = self.set_after(part, assigned.clone(), returned);
                            arms = meet(arms, arm);
                        }
                        _ => {}
                    }
                }

                meet(arms, otherwise)
            }
            // A `catch` may run after any statement of the `try`, so it starts from what came before it.
            NodeKind::Try => {
                let mut after = None;
                let mut finally = None;
                for (number, part) in parts.into_iter().enumerate() {
                    match self.kind(part) {
                        NodeKind::TryCatchClause => {
                            if let Some(block) = self.child(part, NodeKind::Block) {
                                let caught = self.set_after(block, assigned.clone(), returned);
                                after = meet(after, caught);
                            }
                        }
                        NodeKind::TryFinallyClause => finally = self.child(part, NodeKind::Block),
                        _ if number == 0 => {
                            let tried = self.set_after(part, assigned.clone(), returned);
                            after = meet(after, tried);
                        }
                        _ => {}
                    }
                }

                match finally {
                    Some(block) => self.set_after(block, after, returned),
                    None => after,
                }
            }
            // A `match` no arm takes throws, so only its arms reach what follows.
            NodeKind::PatternMatch => {
                let mut parts = parts.into_iter();
                if let Some(matched) = parts.next() {
                    assigned = self.set_after(matched, assigned, returned);
                }
                let mut arms = None;
                for arm in parts {
                    let Some(body) = self
                        .parts(arm)
                        .first()
                        .and_then(|&arm| self.child(arm, NodeKind::PatternMatchArmBody))
                        .and_then(|body| self.parts(body).first().copied())
                    else {
                        continue;
                    };
                    let done = self.set_after(body, assigned.clone(), returned);
                    arms = meet(arms, done);
                }

                arms
            }
            NodeKind::While | NodeKind::DoWhile | NodeKind::For | NodeKind::Foreach | NodeKind::ForOf => {
                let end = self.tables.files[at.file as usize][at.row as usize].end;
                if (at.row..end).any(|row| self.kind(At { file: at.file, row }) == NodeKind::Return) {
                    *returned = meet(returned.take(), assigned.clone());
                }

                assigned
            }
            _ => assigned,
        }
    }

    /// The property `target` writes, as `this.name`, or a bare `name` that binds to a member.
    fn assigned_property(&mut self, target: At) -> Option<Name> {
        let parts = self.parts(target);
        match self.kind(target) {
            NodeKind::PropertyAccess if parts.len() == 2 => {
                let this = self.parts(parts[0]).first().is_some_and(|&one| self.text(self.name(one)) == b"this");

                this.then(|| self.name(parts[1]))
            }
            NodeKind::ConstantAccess => {
                let full = self.name(*parts.first()?);
                let short = self.short_name(full);

                (short != full).then_some(short)
            }
            _ => None,
        }
    }
}
