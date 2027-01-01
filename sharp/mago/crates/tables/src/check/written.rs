//! What the declarations of the project write: a PHP exception's name.

use mago_names::HOST_EXCEPTIONS;
use mago_syntax::cst::NodeKind;

use crate::declarations::At;

use super::Checker;

impl Checker<'_> {
    pub(super) fn written_declarations(&mut self) {
        for file in 0..self.tables.files.len() as u32 {
            if !self.library(file) {
                self.host_exception_names(file);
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
            let host = HOST_EXCEPTIONS.iter().any(|(host, _)| host.as_bytes() == self.text(short));
            if host && !self.tables.plain(named.file) {
                self.found("php-exception-name", named);
            }
        }
    }
}
