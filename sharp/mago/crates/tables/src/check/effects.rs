//! Which methods have an effect, spec section 29, and what a method runs after it maps its routes.
//!
//! A method has an effect when it is declared with one, or calls a method that has one. The walk records each call,
//! and the answers come once every body is walked.

use mago_hash::HashSet;
use mago_syntax::cst::NodeKind;

use crate::declarations::At;
use crate::types::TypeId;

use super::Checker;

/// The callee of a call that has an effect whatever method it reaches, as an `emit` and an `extern` line's `uses` say.
pub(super) const EFFECT: u32 = u32::MAX;

#[derive(Default)]
pub(super) struct Effects {
    /// What the method being checked has called, in the order it runs.
    pub(super) made: Vec<u32>,
    /// Whether it has mapped a route.
    pub(super) routed: bool,
    /// Each method with a method it calls.
    calls: Vec<(u32, u32)>,
    /// The calls each method runs after its first route, with what running each one calls.
    after: Vec<(u32, At, Vec<u32>)>,
    /// What an `extern` line gives an effect: a class and its method, or a class or function and no method.
    externs: HashSet<(Vec<u8>, Vec<u8>)>,
}

impl Checker<'_> {
    /// Reads each `extern` line that gives an effect.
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
                if self.parts(uses).into_iter().all(|one| self.text(self.name(one)) == b"none") {
                    continue;
                }
                let Some(target) = self.child(at, NodeKind::Identifier) else {
                    continue;
                };
                let full = self.text(self.name(target)).to_vec();
                // The line names its target as written, and its method follows the last dot or the type parameters.
                let written = self.text(self.name(at));
                let method = self.child(at, NodeKind::LocalIdentifier).map(|one| self.text(self.name(one)));
                let dotted = written.iter().rposition(|&byte| byte == b'.').map(|dot| &written[dot + 1..]);
                let method = method.or(dotted).unwrap_or_default().to_vec();
                self.effects.externs.insert((full, method));
            }
        }
    }

    /// Whether an `extern` line gives an effect to the method `method` of `class`, or to all of `class`.
    pub(super) fn externed(&self, class: &[u8], method: &[u8]) -> bool {
        !self.effects.externs.is_empty()
            && (self.effects.externs.contains(&(class.to_vec(), method.to_vec()))
                || self.effects.externs.contains(&(class.to_vec(), Vec::new())))
    }

    /// Records the call at `at`, which reaches `callee` on `of`, and whose parts called what `made` holds past `start`.
    pub(super) fn ran(&mut self, at: At, of: Option<TypeId>, callee: u32, start: usize) {
        if of.is_some_and(|of| self.is_routes(of)) {
            self.effects.made.truncate(start);
            self.effects.routed = true;

            return;
        }
        self.effects.made.push(callee);
        // A call inside a lambda runs as part of the call that takes the lambda.
        if self.effects.routed && self.lambdas == 0 {
            let ran = self.effects.made[start..].to_vec();
            self.effects.after.push((self.member, at, ran));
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

    /// Refuses the first call with an effect each method runs after its routes: the matched route's handler runs once
    /// `main` returns, so the call would run before the handler it is written after.
    pub(super) fn effects_after_routes(&mut self) {
        let after = std::mem::take(&mut self.effects.after);
        if after.is_empty() {
            return;
        }
        let mut has: Vec<bool> = self.declarations.members.iter().map(|member| member.effect).collect();
        let reaches = |has: &[bool], callee: u32| callee == EFFECT || has.get(callee as usize) == Some(&true);
        loop {
            let mut more = false;
            for &(caller, callee) in &self.effects.calls {
                if !has[caller as usize] && reaches(&has, callee) {
                    has[caller as usize] = true;
                    more = true;
                }
            }
            if !more {
                break;
            }
        }
        let mut refused = HashSet::default();
        for (method, at, ran) in after {
            if ran.iter().any(|&callee| reaches(&has, callee)) && refused.insert(method) {
                self.found("invalid-effect", at);
            }
        }
    }
}
