//! The `extern` lines, which state what plain PHP does, spec sections 23 and 29.

use mago_codex::metadata::function_like::FunctionLikeMetadata;
use mago_codex::symbol::SymbolKind;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::object::TObject;
use mago_codex::ttype::union::TUnion;
use mago_hash::HashSet;
use mago_syntax::cst::NodeKind;
use mago_word::word;

use super::Checker;
use super::php::Scope;
use crate::declarations::At;
use crate::declarations::Parameter;
use crate::declarations::Sort;
use crate::types::ANY;
use crate::types::INT;
use crate::types::NEVER;
use crate::types::Shape;
use crate::types::TEXT;
use crate::types::TypeId;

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

fn is_closure(one: &TAtomic) -> bool {
    matches!(one, TAtomic::Object(TObject::Named(object)) if object.name.as_bytes().eq_ignore_ascii_case(b"closure"))
}

impl Checker<'_> {
    /// Keeps what each line declares, and where one states a signature.
    pub(super) fn stated_signatures(&mut self) {
        for file in 0..self.tables.files.len() as u32 {
            for row in 0..self.tables.files[file as usize].len() as u32 {
                let at = At { file, row };
                if self.kind(at) != NodeKind::Extern {
                    continue;
                }
                let Some(line) = self.line(at) else {
                    continue;
                };
                // The standard library names a built-in function through `global`, which is no namespace.
                let full = if line.written.starts_with(b"global.") { Vec::new() } else { line.full };
                let declared = (full.to_ascii_lowercase(), line.member.to_ascii_lowercase());
                if self.child(at, NodeKind::FunctionLikeParameterList).is_some() {
                    self.stated.insert(declared.clone(), at);
                }
                self.lined.insert(declared);
            }
        }
    }

    /// Keeps the class and name a line declares the member `number` by, when it is plain PHP's: the standard library
    /// states what its own do.
    pub(super) fn plain_member(&mut self, number: u32, full: &[u8], member: &[u8]) {
        let full = full.to_ascii_lowercase();
        if !full.starts_with(b"sharp\\") {
            self.needs.insert(number, (full, member.to_ascii_lowercase()));
        }
    }

    /// Refuses the use at `at` of the member `member` of plain PHP that no line declares, itself or its class.
    pub(super) fn needs_line(&mut self, member: u32, at: At) {
        let Some(declared) = self.needs.get(&member) else {
            return;
        };
        let class = !declared.0.is_empty() && self.lined.contains(&(declared.0.clone(), Vec::new()));
        if !class && !self.lined.contains(declared) && !self.tables.plain(at.file) {
            self.found_once("missing-extern", at);
        }
    }

    /// Refuses the construction at `at` of a plain PHP class without a constructor that no line declares.
    pub(super) fn needs_class_line(&mut self, class: u32, at: At) {
        if self.declarations.classes[class as usize].at.file as usize >= self.tables.files.len() {
            let full = self.text(self.declarations.classes[class as usize].name).to_ascii_lowercase();
            let whole = (full, Vec::new());
            let own = (whole.0.clone(), b"__construct".to_vec());
            if !self.tables.plain(at.file)
                && !whole.0.starts_with(b"sharp\\")
                && !self.lined.contains(&whole)
                && !self.lined.contains(&own)
            {
                self.found_once("missing-extern", at);
            }
        }
    }

    /// Gives the member `number` the signature a line states for `member` of `full`, in place of the one plain PHP
    /// declares.
    pub(super) fn state(&mut self, number: u32, class: u32, full: &[u8], member: &[u8]) {
        if self.stated.is_empty() {
            return;
        }
        let Some(&at) = self.stated.get(&(full.to_ascii_lowercase(), member.to_ascii_lowercase())) else {
            return;
        };
        let Some(list) = self.child(at, NodeKind::FunctionLikeParameterList) else {
            return;
        };
        let mut parameters = Vec::new();
        for parameter in self.parts(list) {
            let Some(variable) = self.child(parameter, NodeKind::DirectVariable) else {
                continue;
            };
            let variadic = self.text(self.name(parameter)) == b"...";
            let mut taken = self.child(parameter, NodeKind::Hint).map_or(ANY, |hint| self.hint(hint, class, number));
            if variadic {
                taken = self.types.make(Shape::List, 0, &[taken]);
            }
            parameters.push(Parameter {
                name: self.name(variable),
                hint: None,
                default: self.child(parameter, NodeKind::FunctionLikeParameterDefaultValue).is_some(),
                variadic,
                by_reference: false,
                taken: Some(taken),
            });
        }
        let value = self.child(at, NodeKind::Hint).map(|hint| self.hint(hint, class, number));
        let found = &mut self.declarations.members[number as usize];
        found.parameters = parameters.into();
        if let Some(value) = value {
            found.value = Some(value);
        }
    }

    /// Refuses each `extern` line that declares nothing, or what another line declares already.
    pub(super) fn extern_lines(&mut self) {
        let mut declared = HashSet::default();
        let mut namespaces: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
        // The standard library's line is the first of its target.
        let files = 0..self.tables.files.len() as u32;
        let (library, project): (Vec<u32>, Vec<u32>) = files.partition(|&file| self.library(file));
        for file in library.into_iter().chain(project) {
            for row in 0..self.tables.files[file as usize].len() as u32 {
                let at = At { file, row };
                if self.kind(at) != NodeKind::Extern {
                    continue;
                }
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
                if line.written.split(|&byte| byte == b'.').count() > 2 {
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
    }

    /// Whether the file `file` is the standard library's, which declares the namespace `Sharp` or one inside it.
    /// Whether `file` declares a namespace of the project's tests.
    pub(super) fn in_tests(&self, file: u32) -> bool {
        self.declarations.namespaces.get(&file).is_some_and(|&namespace| {
            let name = self.text(namespace);

            name == b"Tests" || name.starts_with(b"Tests\\")
        })
    }

    pub(super) fn library(&self, file: u32) -> bool {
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

    fn line(&mut self, at: At) -> Option<Line> {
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

        let mut full = self.text(self.name(target)).to_vec();
        // A namespace a line gives a library's folder stands for PHP's root namespace.
        if let Some(root) = self.root_name(&full) {
            full = root;
        } else if !member.is_empty() && self.root_name(&[full.as_slice(), b"\\", &member].concat()).is_some() {
            full = Vec::new();
        }

        Some(Line { at, event, written, full, member })
    }

    fn extern_target(&mut self, line: &Line) {
        // The standard library alone names a built-in function of PHP's root namespace, through `global`.
        if let Some(function) = line.written.strip_prefix(b"global.") {
            if !self.plain_function(function) {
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
        let function = match line.full.as_slice() {
            [] => line.member.clone(),
            full => [full, b"\\", &line.member].concat(),
        };
        if !line.member.is_empty() && self.plain_function(&function) {
            // Reading a declaration decodes it, which only a stated signature needs.
            if self.child(line.at, NodeKind::FunctionLikeParameterList).is_some()
                && let Some(native) = self.prelude.get_function(word(&function)).cloned()
            {
                self.extern_signature(line.at, &native, 0);
            }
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
            return;
        }
        if self.child(line.at, NodeKind::FunctionLikeParameterList).is_none() {
            return;
        }
        let native = self.prelude.get_declaring_method(full, word(&line.member)).cloned();
        let called = self.tables.names.intern(&line.full);
        if let Some(native) = native
            && let Some(number) = self.outside_class(called)
        {
            self.extern_signature(line.at, &native, number);
        }
    }

    /// Refuses a stated signature that doesn't fit the native types of the declaration, spec section 23.
    fn extern_signature(&mut self, at: At, native: &FunctionLikeMetadata, class: u32) {
        let Some(list) = self.child(at, NodeKind::FunctionLikeParameterList) else {
            return;
        };
        if let Some(written) = self.child(at, NodeKind::TypeParameterList) {
            let written_names: Vec<Vec<u8>> = self
                .parts(written)
                .into_iter()
                .filter(|&part| self.kind(part) == NodeKind::TypeParameter)
                .filter_map(|part| self.child(part, NodeKind::LocalIdentifier))
                .map(|name| self.text(self.name(name)).to_vec())
                .collect();
            let declared = &self.declarations.classes[class as usize].parameters;
            if declared.len() != written_names.len()
                || declared.iter().zip(&written_names).any(|(one, written)| self.text(one.0) != written.as_slice())
            {
                self.found("invalid-template-parameter", written);
            }
        }
        let scope = Scope { class, member: u32::MAX };
        let stated: Vec<At> = self.parts(list);
        for (number, &parameter) in stated.iter().enumerate() {
            let variadic = || native.parameters.last().filter(|last| last.flags.is_variadic());
            let Some(declared) = native.parameters.get(number).or_else(variadic) else {
                self.found("incompatible-parameter-count", parameter);
                break;
            };
            let Some(hint) = self.child(parameter, NodeKind::Hint) else {
                continue;
            };
            let taken = self.hint(hint, class, u32::MAX);
            if let Some(default) = self.child(parameter, NodeKind::FunctionLikeParameterDefaultValue) {
                for value in self.parts(default) {
                    let got = self.value(value, taken);
                    let code = "invalid-parameter-default-value";
                    self.take(got, taken, value, code, code);
                }
            }
            if let Some(of) = &declared.type_declaration_metadata {
                let union = of.type_union.clone();
                let wanted = self.union(&union, scope);
                if !self.crosses(taken, wanted, &union) {
                    self.found("incompatible-parameter-type", parameter);
                }
            }
        }
        if native.parameters.iter().skip(stated.len()).any(|one| !one.flags.has_default() && !one.flags.is_variadic()) {
            self.found("incompatible-parameter-count", list);
        }
        if let Some(of) = &native.return_type_declaration_metadata
            && let Some(hint) = self.child(at, NodeKind::Hint)
        {
            let union = of.type_union.clone();
            let returned = self.union(&union, scope);
            let stated = self.hint(hint, class, u32::MAX);
            if !self.takes_back(stated, returned, &union) {
                self.found("incompatible-return-type", hint);
            }
        }
    }

    /// Whether a value of the stated type `of` crosses to plain PHP's `wanted`: a backed case as its value, a `List`
    /// or a `Map` as an array, a function value as a closure, and a `Bytes` as its string.
    fn crosses(&mut self, of: TypeId, wanted: TypeId, native: &TUnion) -> bool {
        let made = &self.types.all[of as usize];
        if made.shape == Shape::Union {
            let all = made.arguments.clone();

            return all.iter().all(|&one| self.crosses(one, wanted, native));
        }
        let (shape, key) = (made.shape, made.key);
        if self.fits(of, wanted) {
            return true;
        }
        let has = |test: fn(&TAtomic) -> bool| native.types.iter().any(test);
        match shape {
            Shape::List | Shape::Map => has(TAtomic::is_array),
            Shape::Function => has(TAtomic::is_callable) || has(is_closure),
            Shape::Class => {
                let class = &self.declarations.classes[key as usize];
                let bytes = self.text(class.name) == b"Sharp\\Bytes";

                (class.kind == NodeKind::Enum && (self.fits(INT, wanted) || self.fits(TEXT, wanted)))
                    || (bytes && self.fits(TEXT, wanted))
            }
            _ => false,
        }
    }

    /// Whether the stated type `of` takes what plain PHP returns.
    fn takes_back(&mut self, of: TypeId, returned: TypeId, native: &TUnion) -> bool {
        let made = &self.types.all[returned as usize];
        if made.shape == Shape::Union {
            let all = made.arguments.clone();

            return all.iter().all(|&one| self.takes_back(of, one, native));
        }
        if returned == NEVER || self.fits(returned, of) {
            return true;
        }
        let stated = |shapes: &[Shape]| {
            let made = &self.types.all[of as usize];
            match made.shape {
                Shape::Union => made.arguments.iter().any(|&one| shapes.contains(&self.types.shape(one))),
                shape => shapes.contains(&shape),
            }
        };
        let has = |test: fn(&TAtomic) -> bool| native.types.iter().any(test);
        let bytes = returned == TEXT
            && self.types.shape(of) == Shape::Class
            && self.text(self.declarations.classes[self.types.all[of as usize].key as usize].name) == b"Sharp\\Bytes";

        (has(TAtomic::is_array) && stated(&[Shape::List, Shape::Map]))
            || (has(TAtomic::is_callable) && stated(&[Shape::Function]))
            || bytes
    }

    /// Whether there is a plain PHP function `full`, taking in Composer's files of functions when the built-ins lack it.
    fn plain_function(&mut self, full: &[u8]) -> bool {
        let written = word(full);
        if !self.prelude.function_exists(written) {
            self.load_functions();
        }

        self.prelude.function_exists(written)
    }

    fn namespace_holds(&mut self, namespace: &[u8]) -> bool {
        self.load_functions();
        let prefix = [namespace, b"\\"].concat().to_ascii_lowercase();

        !self.plain.holders(namespace).is_empty()
            || self.prelude.function_likes.keys().any(|key| key.1.as_bytes().starts_with(&prefix))
    }

    /// `extern namespace` names a library's class or function of PHP's root namespace, and gives its folder a
    /// namespace, which no other line gives another folder.
    /// Whether an `extern namespace` line gives the namespace `written`.
    pub(super) fn externed_namespace(&self, written: &[u8]) -> bool {
        (0..self.tables.files.len() as u32).any(|file| {
            (0..self.tables.files[file as usize].len() as u32).map(|row| At { file, row }).any(|at| {
                self.kind(at) == NodeKind::Extern
                    && self
                        .parts(at)
                        .into_iter()
                        .any(|one| self.kind(one) == NodeKind::Identifier && self.text(self.name(one)) == written)
            })
        })
    }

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
        if self.prelude.get_class_like(written).is_none() && !self.plain_function(name) {
            return None;
        }
        let span = match self.prelude.get_class_like(written) {
            Some(class) => class.span,
            None => self.prelude.get_function(written)?.span,
        };
        let file = self.prelude.file_name(span.file_id)?;
        let file = file.as_bytes();

        Some(file[..file.iter().rposition(|&byte| byte == b'/').unwrap_or(0)].to_vec())
    }

    /// Keeps the namespace each `extern namespace` line gives, before any name is read.
    pub(super) fn root_namespaces(&mut self) {
        let mut renamed = Vec::new();
        for file in 0..self.tables.files.len() as u32 {
            for row in 0..self.tables.files[file as usize].len() as u32 {
                let at = At { file, row };
                if self.kind(at) != NodeKind::Extern {
                    continue;
                }
                let named: Vec<At> =
                    self.parts(at).into_iter().filter(|&part| self.kind(part) == NodeKind::Identifier).collect();
                let [target, name] = named[..] else {
                    continue;
                };
                let namespace = self.text(self.name(target)).to_ascii_lowercase();
                let name = self.text(self.name(name)).to_vec();
                let name = name.rsplit(|&byte| byte == b'\\').next().unwrap_or_default();
                if let Some(folder) = self.root_folder(name) {
                    renamed.push((namespace, folder));
                }
            }
        }
        self.renamed = renamed;
    }

    /// The name of PHP's root namespace that `full` stands for, when a line gives its folder the namespace of `full`.
    pub(super) fn root_name(&mut self, full: &[u8]) -> Option<Vec<u8>> {
        let split = full.iter().rposition(|&byte| byte == b'\\')?;
        let (namespace, name) = (full[..split].to_ascii_lowercase(), &full[split + 1..]);
        if !self.renamed.iter().any(|(given, _)| *given == namespace) {
            return None;
        }
        let folder = self.root_folder(name)?;

        self.renamed.contains(&(namespace, folder)).then(|| name.to_vec())
    }

    /// Whether `name` is one of PHP's root namespace that code reaches through a given namespace alone.
    pub(super) fn hidden(&mut self, name: &[u8]) -> bool {
        if name.contains(&b'\\') {
            return false;
        }
        let Some(folder) = self.root_folder(name) else {
            return false;
        };

        self.renamed.iter().any(|(_, given)| *given == folder)
    }

    /// Refuses each `extern` property whose class inherits no magic method to serve it.
    pub(super) fn extern_properties(&mut self) {
        let get = self.tables.names.intern(b"__get");
        let set = self.tables.names.intern(b"__set");
        for number in 1..self.declarations.members.len() as u32 {
            let declared = &self.declarations.members[number as usize];
            let (at, class) = (declared.at, declared.class);
            if at.file as usize >= self.tables.files.len()
                || declared.sort != Sort::Property
                || !self.member_modified(at, b"extern")
            {
                continue;
            }
            let writes = self.member_written(at);
            let instance = self.instance(class);
            if self.find(instance, get).is_none() || writes && self.find(instance, set).is_none() {
                self.found("missing-magic-method", at);
            }
        }
    }
}
