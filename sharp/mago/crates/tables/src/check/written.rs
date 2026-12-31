//! What the declarations of the project write: a type that says nothing, a type parameter nothing names and a PHP
//! exception's name.

use mago_names::HOST_EXCEPTIONS;
use mago_syntax::cst::NodeKind;

use crate::Name;
use crate::declarations::At;

use super::Checker;

impl Checker<'_> {
    pub(super) fn written_declarations(&mut self) {
        for file in 0..self.tables.files.len() as u32 {
            if !self.library(file) {
                self.host_exception_names(file);
            }
        }
        for class in 1..self.declarations.classes.len() as u32 {
            let row = &self.declarations.classes[class as usize];
            let (kind, at, internal) = (row.kind, row.at, row.internal);
            if at.file as usize >= self.tables.files.len() || self.library(at.file) {
                continue;
            }
            if kind == NodeKind::Extension {
                self.unused_extension_parameters(at);
                continue;
            }
            self.unused_type_parameters(at);
            if !internal {
                for part in self.parts(at) {
                    self.imprecise_types(part);
                }
            }
        }
    }

    /// Refuses a name of one of PHP's exceptions, where a type is written, one is made or one is imported.
    fn host_exception_names(&mut self, file: u32) {
        let rows = self.tables.files[file as usize].len() as u32;
        for row in 0..rows {
            let at = At { file, row };
            if !matches!(self.kind(at), NodeKind::Hint | NodeKind::Instantiation | NodeKind::UseItem | NodeKind::Extern)
            {
                continue;
            }
            let Some(named) = self.parts(at).into_iter().find(|&one| !matches!(self.kind(one), NodeKind::Modifier))
            else {
                continue;
            };
            if !matches!(self.kind(named), NodeKind::Identifier | NodeKind::LocalIdentifier) {
                continue;
            }
            let full = self.name(named);
            let short = self.short_name(full);
            // A class of the project keeps its own name.
            if short != full && self.declarations.by_name.contains_key(&full) {
                continue;
            }
            if HOST_EXCEPTIONS.iter().any(|(host, _)| host.as_bytes() == self.text(short)) {
                self.found("php-exception-name", named);
            }
        }
    }

    /// Refuses a public member of the class part `part` whose type names `Any` or `Object`.
    fn imprecise_types(&mut self, part: At) {
        let written = match self.kind(part) {
            NodeKind::Method | NodeKind::NamedConstructor => part,
            NodeKind::Property => match self.parts(part).first() {
                Some(&written) => written,
                None => return,
            },
            _ => return,
        };
        if !self.modified(written, b"public") || self.modified(written, b"override") {
            return;
        }
        let mut hints = Vec::new();
        for one in self.parts(written) {
            match self.kind(one) {
                NodeKind::Hint => hints.push(one),
                NodeKind::FunctionLikeReturnTypeHint => hints.extend(self.child(one, NodeKind::Hint)),
                // A parameter that declares a property is that property's.
                NodeKind::FunctionLikeParameterList => {
                    hints.extend(self.parts(one).into_iter().filter_map(|one| self.child(one, NodeKind::Hint)));
                }
                _ => {}
            }
        }
        for hint in hints {
            if self.names_one_of(hint, [b"Any", b"Object"]) {
                self.found("imprecise-type", hint);
            }
        }
    }

    /// Whether some row below `at` names one of `wanted`.
    fn names_one_of(&self, at: At, wanted: [&[u8]; 2]) -> bool {
        let end = self.tables.files[at.file as usize][at.row as usize].end;

        (at.row..end).map(|row| At { file: at.file, row }).any(|one| {
            matches!(self.kind(one), NodeKind::Identifier | NodeKind::LocalIdentifier)
                && wanted.contains(&self.text(self.name(one)))
        })
    }

    /// Refuses a type parameter of the class at `at`, or of one of its methods, that no type it writes names.
    fn unused_type_parameters(&mut self, at: At) {
        let mut declarers = vec![at];
        declarers.extend(self.parts(at).into_iter().filter(|&part| self.kind(part) == NodeKind::Method));
        for declarer in declarers {
            let Some(list) = self.child(declarer, NodeKind::TypeParameterList) else {
                continue;
            };
            for parameter in self.parts(list) {
                let Some(named) = self.child(parameter, NodeKind::LocalIdentifier) else {
                    continue;
                };
                let wanted = self.name(named);
                if self.text(wanted).starts_with(b"_") {
                    continue;
                }
                let end = self.tables.files[declarer.file as usize][declarer.row as usize].end;
                let skipped = self.tables.files[list.file as usize][list.row as usize].end;
                let used = (declarer.row + 1..end)
                    .filter(|row| !(list.row..skipped).contains(row))
                    .map(|row| At { file: declarer.file, row })
                    .any(|one| {
                        self.kind(one) == NodeKind::Identifier && self.short_name(self.name(one)) == wanted
                            || self.kind(one) == NodeKind::LocalIdentifier && self.name(one) == wanted
                    });
                if !used {
                    self.found("unused-template-parameter", named);
                }
            }
        }
    }

    /// Refuses a static member of the extension at `at` that writes no type naming one of the extension's parameters.
    fn unused_extension_parameters(&mut self, at: At) {
        let Some(list) = self.child(at, NodeKind::TypeParameterList) else {
            return;
        };
        for parameter in self.parts(list) {
            let Some(wanted) = self.child(parameter, NodeKind::LocalIdentifier).map(|one| self.name(one)) else {
                continue;
            };
            for method in self.parts(at) {
                if self.kind(method) == NodeKind::Method
                    && self.modified(method, b"static")
                    && !self.writes(method, wanted)
                    && let Some(named) = self.child(method, NodeKind::LocalIdentifier)
                {
                    self.found("unused-template-parameter", named);
                }
            }
        }
    }

    /// Whether some row below `at` is the name `wanted`.
    fn writes(&mut self, at: At, wanted: Name) -> bool {
        let end = self.tables.files[at.file as usize][at.row as usize].end;

        (at.row + 1..end).map(|row| At { file: at.file, row }).any(|one| {
            self.kind(one) == NodeKind::Identifier && self.short_name(self.name(one)) == wanted
                || self.kind(one) == NodeKind::LocalIdentifier && self.name(one) == wanted
        })
    }
}
