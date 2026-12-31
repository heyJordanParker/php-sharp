//! A nullable parameter the method rejects on every path, spec section 14.4.

use mago_syntax::cst::NodeKind;

use super::Checker;
use super::Level;
use crate::Name;
use crate::declarations::At;
use crate::types::NULL;

/// A parameter written with `?`, and each row that reads it while it may still be null.
pub(super) struct Watched {
    local: usize,
    parameter: At,
    reads: Vec<u32>,
}

impl Checker<'_> {
    /// Watches the parameter at `parameter`, which was just declared, when it is written with `?` and not promoted.
    pub(super) fn watch(&mut self, parameter: At) {
        let mut hint = self.child(parameter, NodeKind::Hint);
        while let Some(at) = hint
            && matches!(self.kind(at), NodeKind::Hint | NodeKind::ReadonlyHint | NodeKind::ParenthesizedHint)
        {
            hint = self.parts(at).last().copied();
        }
        let nullable = hint.is_some_and(|at| self.kind(at) == NodeKind::NullableHint);
        if nullable && self.child(parameter, NodeKind::Modifier).is_none() {
            let local = self.locals.len() - 1;
            self.watched.push(Watched { local, parameter, reads: Vec::new() });
        }
    }

    /// Keeps the read of `local` at `at`, when it is watched and may be null there.
    pub(super) fn watched_read(&mut self, local: usize, at: At) {
        if self.types.holds(self.now.types[local], NULL)
            && let Some(watched) = self.watched.iter_mut().find(|one| one.local == local)
        {
            watched.reads.push(at.row);
        }
    }

    /// Refuses each watched parameter of `body`, which every read that may still be null only rejects.
    pub(super) fn rejected_parameters(&mut self, body: At) {
        for watched in std::mem::take(&mut self.watched) {
            if self.types.holds(self.now.types[watched.local], NULL) {
                continue;
            }
            let called = self.locals[watched.local].name;
            let end = self.tables.files[body.file as usize][body.row as usize].end;
            let mut rejections = Vec::new();
            let mut assigned = false;
            for row in body.row..end {
                let at = At { file: body.file, row };
                let parts = self.parts(at);
                match self.kind(at) {
                    NodeKind::Binary if parts.len() == 3 && self.text(self.name(parts[1])) == b"??" => {
                        let thrown = self.unwrapped(parts[2]);
                        if self.kind(thrown) == NodeKind::Throw {
                            rejections.extend(self.reads_of(parts[0], called));
                        }
                    }
                    NodeKind::If => rejections.extend(self.rejecting_if(at, called)),
                    NodeKind::Assignment => {
                        assigned |= parts.first().is_some_and(|&to| self.reads_of(to, called).is_some());
                    }
                    _ => {}
                }
            }
            if !assigned && !rejections.is_empty() && watched.reads.iter().all(|read| rejections.contains(read)) {
                self.found_at("rejected-nullable-parameter", watched.parameter, Level::Warning);
            }
        }
    }

    pub(super) fn unwrapped(&self, mut at: At) -> At {
        while self.kind(at) == NodeKind::Parenthesized
            && let Some(&inner) = self.parts(at).first()
        {
            at = inner;
        }

        at
    }

    /// The row of `at`, when it reads the local `called`.
    fn reads_of(&mut self, at: At, called: Name) -> Option<u32> {
        let at = self.unwrapped(at);
        if self.kind(at) != NodeKind::ConstantAccess {
            return None;
        }
        let full = self.name(*self.parts(at).first()?);

        (self.short_name(full) == called).then_some(at.row)
    }

    /// The read an `if (called == null) { throw …; }` with no other branch rejects.
    fn rejecting_if(&mut self, at: At, called: Name) -> Option<u32> {
        let &[condition, body] = self.parts(at).as_slice() else {
            return None;
        };
        let statement = *self.parts(body).first()?;
        let &[thrown] = self.parts(statement).as_slice() else {
            return None;
        };
        if !self.always_throws(thrown) {
            return None;
        }
        let condition = self.unwrapped(condition);
        let parts = self.parts(condition);
        if self.kind(condition) != NodeKind::Binary || parts.len() != 3 || self.text(self.name(parts[1])) != b"==" {
            return None;
        }
        let null = |checker: &mut Self, at: At| {
            let at = checker.unwrapped(at);

            checker.kind(at) == NodeKind::Literal && checker.text(checker.name(at)) == b"null"
        };
        if null(self, parts[2]) {
            self.reads_of(parts[0], called)
        } else if null(self, parts[0]) {
            self.reads_of(parts[2], called)
        } else {
            None
        }
    }

    fn always_throws(&self, at: At) -> bool {
        match self.kind(at) {
            NodeKind::Block => self.parts(at).last().is_some_and(|&last| self.always_throws(last)),
            NodeKind::ExpressionStatement => self.parts(at).first().is_some_and(|&one| self.always_throws(one)),
            NodeKind::Parenthesized => self.always_throws(self.unwrapped(at)),
            kind => kind == NodeKind::Throw,
        }
    }
}
