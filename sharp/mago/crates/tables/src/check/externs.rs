//! The `extern` lines, which state what plain PHP does, spec sections 23 and 29.

use mago_codex::symbol::SymbolKind;
use mago_hash::HashSet;
use mago_syntax::cst::NodeKind;
use mago_word::word;

use super::Checker;
use crate::declarations::At;

/// What one line declares, as written.
struct Line {
    at: At,
    event: bool,
    /// The target as the code writes it, with its member.
    written: Vec<u8>,
    /// The class or namespace the target resolves to.
    full: Vec<u8>,
    member: Vec<u8>,
}

impl Checker<'_> {
    /// Refuses each `extern` line that declares nothing, or what another line declares already.
    pub(super) fn extern_lines(&mut self) {
        let mut lines = Vec::new();
        for file in 0..self.tables.files.len() as u32 {
            let library = self.library(file);
            for row in 0..self.tables.files[file as usize].len() as u32 {
                let at = At { file, row };
                if self.kind(at) == NodeKind::Extern {
                    lines.push((!library, at));
                }
            }
        }
        // The standard library's line is the first of its target.
        lines.sort_by_key(|&(project, at)| (project, at.file, at.row));
        let mut declared = HashSet::default();
        let mut namespaces: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
        for (_, at) in lines {
            // `extern namespace` alone names two things: the namespace and what it is given for.
            let named: Vec<At> =
                self.parts(at).into_iter().filter(|&part| self.kind(part) == NodeKind::Identifier).collect();
            if let [target, name] = named[..] {
                self.extern_namespace(at, target, name, &mut namespaces);
                continue;
            }
            let Some(line) = self.line(at) else {
                continue;
            };
            if line.written.iter().filter(|&&byte| byte == b'.').count() > 1 {
                self.found("non-existent-class-like", line.at);
                continue;
            }
            if !declared.insert((line.full.to_ascii_lowercase(), line.member.to_ascii_lowercase())) {
                self.found("duplicate-extern", line.at);
                continue;
            }
            self.extern_target(&line);
        }
    }

    /// Whether the file `file` is the standard library's, which declares the namespace `Sharp` or one inside it.
    fn library(&self, file: u32) -> bool {
        let rows = self.tables.files[file as usize].len() as u32;
        let Some(namespace) = (0..rows).map(|row| At { file, row }).find(|&at| self.kind(at) == NodeKind::Namespace)
        else {
            return false;
        };
        let Some(name) = self.child(namespace, NodeKind::Identifier) else {
            return false;
        };
        let name = self.text(self.name(name));

        name == b"Sharp" || name.starts_with(b"Sharp\\")
    }

    fn line(&self, at: At) -> Option<Line> {
        let text = self.text(self.name(at));
        let (event, written) = match text.strip_prefix(b"event ") {
            Some(written) => (true, written),
            None => (false, text),
        };
        let target = self.child(at, NodeKind::Identifier)?;
        let after = self.child(at, NodeKind::LocalIdentifier).map(|one| self.text(self.name(one)));
        let dotted = written.iter().rposition(|&byte| byte == b'.').map(|dot| &written[dot + 1..]);
        let member = after.or(dotted).unwrap_or_default().to_vec();
        let mut written = written.to_vec();
        if let Some(after) = after {
            written.push(b'.');
            written.extend_from_slice(after);
        }

        Some(Line { at, event, written, full: self.text(self.name(target)).to_vec(), member })
    }

    fn extern_target(&mut self, line: &Line) {
        // The standard library alone names a built-in function of PHP's root namespace, through `global`.
        if let Some(function) = line.written.strip_prefix(b"global.") {
            if self.plain_function(function).is_none() {
                self.found("non-existent-function", line.at);
            }
            return;
        }
        let called = self.tables.names.intern(&line.full);
        if let Some(&class) = self.declarations.by_name.get(&called)
            && (self.declarations.classes[class as usize].at.file as usize) < self.tables.files.len()
        {
            self.found("extern-on-sharp", line.at);
            return;
        }
        if self.outside_class(called).is_some() {
            self.extern_member(line);
            return;
        }
        let function = [line.full.as_slice(), b"\\", &line.member].concat();
        if !line.member.is_empty() && self.plain_function(&function).is_some() {
            return;
        }
        // A namespace that holds something, whose function the line names.
        let code = if !line.member.is_empty() && self.namespace_holds(&line.full) {
            "non-existent-function"
        } else {
            "non-existent-class-like"
        };
        self.found(code, line.at);
    }

    fn extern_member(&mut self, line: &Line) {
        let full = word(&line.full);
        let Some(class) = self.prelude.get_class_like(full) else {
            return;
        };
        if line.event && !matches!(class.kind, SymbolKind::Class) {
            self.found("invalid-event", line.at);
            return;
        }
        if line.member.is_empty() {
            return;
        }
        // A call takes the line of the class that declares its method, so one of an inherited method declares nothing.
        let own = class.name;
        let declaring = self.prelude.get_declaring_method_class(full, word(&line.member));
        if declaring.is_none_or(|declaring| !declaring.as_bytes().eq_ignore_ascii_case(own.as_bytes())) {
            self.found("non-existent-method", line.at);
        }
    }

    /// The plain PHP function `full`, taking in Composer's files of functions when the built-ins lack it.
    fn plain_function(&mut self, full: &[u8]) -> Option<mago_word::Word> {
        let written = word(full);
        if self.prelude.get_function(written).is_none() {
            self.load_functions();
        }

        self.prelude.get_function(written).map(|_| written)
    }

    fn namespace_holds(&mut self, namespace: &[u8]) -> bool {
        self.load_functions();
        let prefix = [namespace, b"\\"].concat().to_ascii_lowercase();

        !self.plain.holders(namespace).is_empty()
            || self.prelude.function_likes.keys().any(|key| key.1.as_bytes().starts_with(&prefix))
    }

    /// `extern namespace` names a library's class or function of PHP's root namespace, and gives its folder a
    /// namespace, which no other line gives another folder.
    fn extern_namespace(&mut self, at: At, target: At, name: At, given: &mut Vec<(Vec<u8>, Vec<u8>)>) {
        let namespace = self.text(self.name(target)).to_vec();
        // The name is written as the library declares it, whatever the file's namespace makes of it.
        let name = self.text(self.name(name)).to_vec();
        let name = name.rsplit(|&byte| byte == b'\\').next().unwrap_or_default();
        let Some(folder) = self.root_folder(name) else {
            self.found("non-existent-class-like", at);
            return;
        };
        let holders = self.plain.holders(&namespace);
        let taken = !holders.is_empty() && !holders.contains(&folder);
        let earlier = given.iter().any(|(other, its)| *its == folder || other.eq_ignore_ascii_case(&namespace));
        if taken || earlier {
            self.found("duplicate-extern", at);
            return;
        }
        given.push((namespace, folder));
    }

    /// The folder of the plain PHP class or function `name` of PHP's root namespace.
    fn root_folder(&mut self, name: &[u8]) -> Option<Vec<u8>> {
        let written = word(name);
        if self.prelude.get_class_like(written).is_none() {
            self.load(name);
        }
        if self.prelude.get_class_like(written).is_none() {
            self.plain_function(name);
        }
        let span = match self.prelude.get_class_like(written) {
            Some(class) => class.span,
            None => self.prelude.get_function(written)?.span,
        };
        let file = self.prelude.file_name(span.file_id)?;
        let file = file.as_bytes();

        Some(file[..file.iter().rposition(|&byte| byte == b'/').unwrap_or(0)].to_vec())
    }
}
