//! What an import names, spec section 4: a class, or a namespace of functions.

use mago_word::word;

use crate::Name;
use crate::declarations::At;

use super::Checker;

impl Checker<'_> {
    /// Refuses each import that names nothing a file imports.
    pub(super) fn imports(&mut self) {
        // Each namespace, and whether a PHP# file declares a class in it.
        let held: Vec<Name> = self.declarations.namespaces.values().copied().collect();
        for (at, full) in self.declarations.imported.clone() {
            if let Some(&class) = self.declarations.by_name.get(&full)
                && self.declarations.classes[class as usize].internal
                && !self.within(class, at)
            {
                self.found("internal-access", at);
            }
            if let Some(&class) = self.declarations.by_name.get(&full) {
                self.uses_test_code(class, at);
            }
            // The analysis SDK serves extension hosts alone, since only a host loads its code.
            let written = self.tables.names.text(full);
            let analysis = written.eq_ignore_ascii_case(b"Sharp\\Analysis")
                || written.get(..15).is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"Sharp\\Analysis\\"));
            if analysis && !self.library(at.file) && !self.hosted(at.file) {
                self.found("analysis-outside-host", at);
            }
            if !self.library(at.file) {
                self.imported(at, full, &held);
            }
        }
    }

    fn imported(&mut self, at: At, full: Name, held: &[Name]) {
        let written = self.tables.names.text(full).to_vec();
        let under =
            |root: &[u8]| written == root || written.strip_prefix(root).is_some_and(|rest| rest.starts_with(b"\\"));
        if under(b"Sharp\\Internal") {
            return self.found("internal-outside-library", at);
        }
        // The analysis SDK's plain PHP names are gone: it is `Sharp.Analysis`.
        if under(b"Mago\\Sdk") {
            return self.found("renamed-sdk-name", at);
        }
        if under(b"PHPUnit") {
            return self.found("phpunit-import", at);
        }
        if written.contains(&b'\\') && self.list_refuses(at.file, &written) {
            self.found("unlisted-import", at);
        }
        if self.declarations.by_name.contains_key(&full) || self.outside_class(full).is_some() {
            return;
        }
        self.load_functions();
        let last = written.rsplit(|&byte| byte == b'\\').next().unwrap_or_default();
        // A root function is named with no import, so only one of a namespace is mistaken for an import.
        if last.len() < written.len() {
            if last.first().is_some_and(u8::is_ascii_lowercase) && self.prelude.get_function(word(&written)).is_some() {
                return self.found("function-import", at);
            }
            if self.prelude.get_constant(word(&written)).is_some() || self.outside_constant(full).is_some() {
                return self.found("constant-import", at);
            }
        }
        let prefix = [written.as_slice(), b"\\"].concat();
        let within = |name: &[u8]| name.len() > prefix.len() && name[..prefix.len()].eq_ignore_ascii_case(&prefix);
        let functions = self
            .prelude
            .function_likes
            .map()
            .keys()
            .any(|(class, function)| class.is_empty() && within(function.as_bytes()));
        if functions || self.externed_namespace(&written) {
            return;
        }
        if held.iter().any(|&namespace| self.text(namespace) == written) || !self.plain.holders(&written).is_empty() {
            return self.found("class-namespace-import", at);
        }
        // A PHP# type is named in the case its declaration writes.
        let miscased =
            self.declarations.classes.iter().any(|class| self.text(class.name).eq_ignore_ascii_case(&written));
        self.found(if miscased { "non-existent-class-like" } else { "non-existent-use-import" }, at);
    }
}
