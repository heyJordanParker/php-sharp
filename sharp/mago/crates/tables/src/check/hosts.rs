//! What the files of an extension host alone may do, spec section 33: import `Sharp.Analysis`, and read the app
//! without ever running it.

use mago_syntax::cst::NodeKind;

use super::Checker;
use crate::declarations::At;

impl Checker<'_> {
    /// Whether the file `file` is one of an extension host's.
    pub(super) fn hosted(&self, file: u32) -> bool {
        self.tables.paths.get(file as usize).is_some_and(|path| self.tables.hosts.contains(path))
    }

    /// Refuses each place a host's file runs a class of the app, which a check reads and never runs.
    pub(super) fn check_runs_app(&mut self) {
        for file in 0..self.tables.files.len() as u32 {
            if !self.hosted(file) {
                continue;
            }
            let count = self.tables.files[file as usize].len() as u32;
            let mut row = 0;
            while row < count {
                let at = At { file, row };
                // `nameof` names its expression, and runs none of it.
                if self.kind(at) == NodeKind::NameOf {
                    row = self.tables.files[file as usize][row as usize].end;
                    continue;
                }
                row += 1;
                self.runs_app(at);
            }
        }
    }

    fn runs_app(&mut self, at: At) {
        let parts = self.parts(at);
        match (self.kind(at), parts.as_slice()) {
            (NodeKind::Instantiation, &[class, ..]) => {
                let class = match self.kind(class) {
                    NodeKind::GenericClass => self.parts(class).first().copied().unwrap_or(class),
                    _ => class,
                };
                if self.of_the_app(class) {
                    self.found("check-runs-the-app", at);
                }
            }
            (NodeKind::PropertyAccess | NodeKind::NullSafePropertyAccess, &[before, ..]) => {
                if self.kind(before) == NodeKind::ConstantAccess && self.of_the_app(before) {
                    self.found("check-runs-the-app", at);
                }
            }
            (NodeKind::MethodCall | NodeKind::NullSafeMethodCall, &[before, after, ..]) => {
                // A `Class<T>` of the app gives its name, and every other member of it loads the class.
                let runs = match self.kind(before) {
                    NodeKind::TypeOf => {
                        let named = self.parts(before).first().is_some_and(|&hint| self.of_the_app(hint));

                        named && self.text(self.name(after)) != b"name"
                    }
                    NodeKind::ConstantAccess => self.of_the_app(before),
                    _ => false,
                };
                if runs {
                    self.found("check-runs-the-app", at);
                }
            }
            (NodeKind::Extends | NodeKind::Implements | NodeKind::Inheritance, _) => {
                for &above in &parts {
                    if self.of_the_app(above) {
                        self.found("check-runs-the-app", above);
                    }
                }
            }
            _ => {}
        }
    }

    /// Whether `named`, or the name written in it, is of a class of the app: a file of the project holds it, outside
    /// the standard library, the packages and the hosts' folders.
    fn of_the_app(&mut self, mut named: At) -> bool {
        while matches!(self.kind(named), NodeKind::ConstantAccess | NodeKind::Hint) {
            let Some(&inner) = self.parts(named).first() else {
                return false;
            };
            named = inner;
        }
        if !matches!(self.kind(named), NodeKind::Identifier | NodeKind::LocalIdentifier) {
            return false;
        }
        let full = self.name(named);
        let short = self.short_name(full);
        // A class's name opens in upper case, as no local's does.
        if !self.text(short).first().is_some_and(u8::is_ascii_uppercase) {
            return false;
        }
        let Some(class) = self.class_named(full, named) else {
            return false;
        };
        let declared = &self.declarations.classes[class as usize];
        let file = declared.at.file;
        if (file as usize) >= self.tables.files.len() {
            let name = self.tables.names.text(declared.name).to_ascii_lowercase();

            return self.app_plain.contains(&name);
        }
        let Some(path) = self.tables.paths.get(file as usize) else {
            return false;
        };

        !self.library(file)
            && !self.hosted(file)
            && !path.starts_with(b"vendor/")
            && !self.tables.own_packages.iter().any(|folder| path.starts_with(folder))
    }
}
