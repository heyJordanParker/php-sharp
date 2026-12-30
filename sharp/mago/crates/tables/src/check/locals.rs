//! A `let` local that changes and is read nowhere.

use crate::declarations::At;

use super::Checker;

/// How the code uses a local that changes.
pub(super) struct Kept {
    pub read: bool,
    pub change: Option<At>,
    /// How many lambdas are around its declaration.
    pub lambdas: u32,
}

impl Checker<'_> {
    /// A change of `local` at `at`. In a lambda the local outlives, the change is read.
    pub(super) fn changed(&mut self, local: usize, at: At) {
        if let Some(kept) = &mut self.locals[local].kept {
            if self.lambdas > kept.lambdas {
                kept.read = true;
            }
            kept.change = Some(at);
        }
    }

    pub(super) fn was_read(&self, local: usize) -> bool {
        self.locals[local].kept.as_ref().is_some_and(|kept| kept.read)
    }

    /// Takes back the read of `local` that evaluating it as what a change writes counted.
    pub(super) fn set_read(&mut self, local: usize, read: bool) {
        if let Some(kept) = &mut self.locals[local].kept {
            kept.read = read;
        }
    }

    /// Refuses the locals from the `count`th that lose their last change.
    pub(super) fn lost(&mut self, count: usize) {
        let lost: Vec<At> = self.locals[count..]
            .iter()
            .filter_map(|local| local.kept.as_ref())
            .filter(|kept| !kept.read)
            .filter_map(|kept| kept.change)
            .collect();
        for at in lost {
            self.found("write-only-local", at);
        }
    }

    /// The local at the root of an index write's target.
    pub(super) fn index_root(&mut self, mut at: At) -> Option<usize> {
        let mut through = false;
        while matches!(self.kind(at), mago_syntax::cst::NodeKind::ArrayAccess | mago_syntax::cst::NodeKind::ArrayAppend)
        {
            at = *self.parts(at).first()?;
            through = true;
        }

        if through { self.read(at) } else { None }
    }
}
