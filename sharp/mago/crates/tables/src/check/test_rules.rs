//! What a test method and a test class may write, spec section 32.

use mago_syntax::cst::NodeKind;

use super::Checker;
use crate::declarations::At;
use crate::declarations::Sort;

impl Checker<'_> {
    /// Refuses a test method of `class` that proves nothing or skips what it proves.
    pub(super) fn test_method(&mut self, at: At, named: At) {
        if !self.is_test(at) {
            return;
        }
        let end = self.tables.files[at.file as usize][at.row as usize].end;
        let mut checks = false;
        // Where the lambda being passed over ends.
        let mut nested = at.row;
        for row in at.row + 1..end {
            let one = At { file: at.file, row };
            match self.kind(one) {
                NodeKind::Closure | NodeKind::ArrowFunction if row >= nested => {
                    nested = self.tables.files[at.file as usize][row as usize].end;
                }
                NodeKind::Return if row >= nested => self.found("test-early-return", one),
                NodeKind::MethodCall => {
                    let parts = self.parts(one);
                    let &[before, called, arguments] = parts.as_slice() else {
                        continue;
                    };
                    let called = self.text(self.name(called));
                    if !matches!(called, b"that" | b"require" | b"throws") || !self.expects(before) {
                        continue;
                    }
                    checks = true;
                    let always = self.text(self.name(one)) != b"throws"
                        && self.parts(arguments).first().is_some_and(|&argument| {
                            self.parts(argument)
                                .first()
                                .is_some_and(|&value| self.text(self.name(self.unwrapped(value))) == b"true")
                        });
                    if always && self.text(self.name(parts[1])) == b"that" {
                        self.found("constant-expectation", one);
                    }
                }
                _ => {}
            }
        }
        if !checks {
            self.found("test-without-expect", named);
        }
    }

    /// Refuses a test class that calls a constructor above it: `sharp test` creates it with no argument.
    pub(super) fn test_class(&mut self, class: u32) {
        let mut all = self.ancestors(class);
        all.push(class);
        let tests = all.into_iter().any(|one| {
            let members: Vec<u32> = self.declarations.classes[one as usize].members.values().copied().collect();

            members.into_iter().any(|member| {
                let declared = &self.declarations.members[member as usize];
                let at = declared.at;

                declared.sort == Sort::Method && (at.file as usize) < self.tables.files.len() && self.is_test(at)
            })
        });
        if !tests {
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

    fn is_test(&mut self, at: At) -> bool {
        let lists: Vec<At> =
            self.parts(at).into_iter().filter(|&one| self.kind(one) == NodeKind::AttributeList).collect();
        let attributes: Vec<At> = lists.into_iter().flat_map(|list| self.parts(list)).collect();

        self.has_attribute(&attributes, b"Test")
    }

    /// Whether `before`, which a call is made on, is `Sharp.Testing`'s `Expect`.
    fn expects(&mut self, before: At) -> bool {
        let named = self.parts(before).first().copied().unwrap_or(before);
        let full = self.name(named);
        let short = self.short_name(full);
        let full = self.declarations.imports.get(&(before.file, short)).copied().unwrap_or(full);

        self.text(full) == b"Sharp\\Testing\\Expect"
    }
}
