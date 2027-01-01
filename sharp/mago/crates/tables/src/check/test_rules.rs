//! What a test class may write, spec section 32.

use mago_syntax::cst::NodeKind;

use super::Checker;
use crate::declarations::At;

impl Checker<'_> {
    /// Refuses a test class that calls a constructor above it: `sharp test` creates it with no argument.
    pub(super) fn test_constructor(&mut self, class: u32) {
        if !self.test_class(class) {
            return;
        }
        let at = self.declarations.classes[class as usize].at;
        let end = self.tables.files[at.file as usize][at.row as usize].end;
        for row in at.row..end {
            let one = At { file: at.file, row };
            if self.kind(one) == NodeKind::ConstructorInitializer {
                self.found("test-class-super-call", one);
            }
        }
    }
}
