//! What running a test can reach.
//!
//! It is rapid type analysis: a call through an interface or an open class reaches only the classes reached code
//! creates, and a class the container builds takes the services its modules bind.

use std::hash::DefaultHasher;
use std::hash::Hash;
use std::hash::Hasher;

use mago_codex::identifier::method::MethodIdentifier;
use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::class_like::ClassLikeMetadata;
use mago_codex::reference::ReferenceOrigin;
use mago_codex::reference::SymbolReferenceKind;
use mago_codex::reference::SymbolReferenceParts;
use mago_codex::symbol::SymbolIdentifier;
use mago_codex::ttype::TType;
use mago_codex::ttype::TypeRef;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::object::TObject;
use mago_codex::ttype::union::TUnion;
use mago_database::file::FileId;
use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_word::Word;
use mago_word::WordMap;
use mago_word::WordSet;
use mago_word::empty_word;
use mago_word::word;

use crate::statement::module::Dependency;
use crate::statement::module::TestServices;

/// The method that makes a class a program, which the container builds.
const PROGRAM_ENTRY: &str = "main";

/// Every declaration running a test can reach, and every class it can create.
#[derive(Debug, Default)]
pub struct Reach {
    /// Each reached class-like, function or member, as the references name it.
    pub symbols: HashSet<SymbolIdentifier>,
    /// Each class-like an object of which reached code can create.
    pub created: WordSet,
    /// Each module file whose binding serves a class the container builds.
    pub modules: HashSet<FileId>,
}

/// The references of an analysis by where each is made, built once and walked from any test.
pub struct ReferenceGraph<'codebase> {
    codebase: &'codebase CodebaseMetadata,
    references: HashMap<SymbolIdentifier, Vec<(SymbolIdentifier, SymbolReferenceKind)>>,
    /// The hash of each declaration: a member's covers its body, and a class-like's only its declaration.
    definitions: HashMap<SymbolIdentifier, u64>,
}

impl<'codebase> ReferenceGraph<'codebase> {
    #[must_use]
    pub fn new(codebase: &'codebase CodebaseMetadata, parts: SymbolReferenceParts<'_>) -> Self {
        let mut references: HashMap<_, Vec<_>> = HashMap::default();
        parts.for_each_reference(|origin, target, kind| {
            // An override names what it replaces and a return value's use names its function: neither runs it.
            if let ReferenceOrigin::Symbol(from) = origin
                && !matches!(kind, SymbolReferenceKind::OverriddenMember | SymbolReferenceKind::FunctionLikeReturn)
            {
                references.entry(from).or_default().push((target, kind));
            }
        });

        Self { codebase, references, definitions: definition_hashes(codebase) }
    }

    /// One hash of everything `reach` holds, the same as long as none of it changes, wherever it sits in its file.
    #[must_use]
    pub fn fingerprint(&self, reach: &Reach) -> u64 {
        let mut parts: Vec<(&[u8], &[u8], u64)> = reach
            .symbols
            .iter()
            .filter_map(|symbol| {
                let hash = self.definitions.get(symbol)?;

                Some((symbol.0.as_bytes(), symbol.1.as_bytes(), *hash))
            })
            .chain(reach.modules.iter().filter_map(|file| {
                let signature = self.codebase.get_file_signature(file)?;

                Some((&b""[..], &b""[..], signature.hash))
            }))
            .collect();
        parts.sort_unstable();
        let mut hasher = DefaultHasher::new();
        for part in &parts {
            part.hash(&mut hasher);
        }

        hasher.finish()
    }

    /// Everything the test `method` of the class keyed `class` can reach, with the services its file's test module,
    /// or else the base modules, give it.
    #[must_use]
    pub fn reach(&self, class: Word, method: Word) -> Reach {
        let file = self.codebase.get_class_like(class).map(|class| class.span.file_id);
        let mut walk = Walk {
            graph: self,
            services: TestServices::new(self.codebase, file),
            reach: Reach::default(),
            pending: Vec::new(),
            called: WordMap::default(),
            built: WordSet::default(),
        };
        walk.build(class);
        walk.visit((class, method));
        while let Some(symbol) = walk.pending.pop() {
            walk.follow(symbol);
        }

        walk.reach
    }
}

struct Walk<'graph, 'codebase> {
    graph: &'graph ReferenceGraph<'codebase>,
    services: TestServices<'codebase>,
    reach: Reach,
    pending: Vec<SymbolIdentifier>,
    /// The methods called on each class-like, so a class created later runs its own.
    called: WordMap<WordSet>,
    /// Each class whose services the walk has built.
    built: WordSet,
}

impl Walk<'_, '_> {
    fn visit(&mut self, symbol: SymbolIdentifier) {
        if self.reach.symbols.insert(symbol) {
            self.pending.push(symbol);
        }
    }

    fn follow(&mut self, symbol: SymbolIdentifier) {
        let graph = self.graph;
        for (target, kind) in graph.references.get(&symbol).into_iter().flatten() {
            let (class, member) = *target;
            self.visit(*target);
            if class == empty_word() {
                continue;
            }
            if member == empty_word() {
                if *kind == SymbolReferenceKind::Body {
                    self.named(class);
                }
                continue;
            }
            // An enum's cases are its objects, which no `new` creates.
            if (member == word("__construct") && *kind == SymbolReferenceKind::Body)
                || graph.codebase.get_class_like(class).is_some_and(|class| class.kind.is_enum())
            {
                self.create(class);
            }
            self.call(class, member);
        }
    }

    /// Records that a body names `class`, which can make an object of it from data, as `Json.parse<T>` does: a
    /// program the container builds, or each variant of a tagged class and each class its properties hold.
    fn named(&mut self, class: Word) {
        let codebase = self.graph.codebase;
        let Some(metadata) = codebase.get_class_like(class) else {
            return;
        };
        if metadata.declaring_method_ids.contains_key(&word(PROGRAM_ENTRY)) {
            self.build(class);
            // The engine calls `main`, as for `TestServer<TFront>`, with no call written.
            self.call(class, word(PROGRAM_ENTRY));
            return;
        }
        if metadata.kind.is_interface() {
            return;
        }
        let mut made = vec![class];
        let mut seen = WordSet::default();
        while let Some(one) = made.pop() {
            if !seen.insert(one) {
                continue;
            }
            let Some(metadata) = codebase.get_class_like(one) else {
                continue;
            };
            self.create(one);
            if metadata.is_tagged() {
                made.extend(codebase.get_all_descendants(one).into_iter().map(|child| codebase.class_key(child)));
            }
            for property in metadata.properties.values() {
                if let Some(r#type) = &property.type_metadata {
                    made.extend(class_names(&r#type.type_union).map(|name| codebase.class_key(name)));
                }
            }
        }
    }

    /// Creates `class` as the container does, with the services its main constructor takes.
    fn build(&mut self, class: Word) {
        self.create(class);
        if !self.built.insert(class) {
            return;
        }
        let Some(metadata) = self.graph.codebase.get_class_like(class) else {
            return;
        };
        for dependency in self.services.dependencies(metadata) {
            match dependency {
                Dependency::Class(one) => {
                    let one = self.graph.codebase.class_key(one);
                    self.create(one);
                }
                Dependency::Expression(lambda) => self.visit((empty_word(), lambda)),
                Dependency::Module(file) => {
                    self.reach.modules.insert(file);
                }
            }
        }
    }

    /// Records that `method` is called on `class`, and reaches what runs for it on each created class that is one.
    fn call(&mut self, class: Word, method: Word) {
        if !self.called.entry(class).or_default().insert(method) {
            return;
        }
        self.dispatch(class, method);
        let created: Vec<Word> = self.reach.created.iter().copied().collect();
        for one in created {
            if self.is_a(one, class) {
                self.dispatch(one, method);
            }
        }
    }

    /// Reaches the method that runs when `method` is called on an object of `class`.
    fn dispatch(&mut self, class: Word, method: Word) {
        let declaring = self.graph.codebase.get_declaring_method_identifier(&MethodIdentifier::new(class, method));
        let owner = self.graph.codebase.class_key(declaring.get_class_name());
        self.visit((owner, declaring.get_method_name()));
    }

    fn is_a(&self, class: Word, ancestor: Word) -> bool {
        let codebase = self.graph.codebase;
        class == ancestor
            || codebase.get_class_like(class).is_some_and(|metadata| {
                let parents = metadata.all_parent_classes.iter().chain(&metadata.all_parent_interfaces);
                parents.chain(&metadata.used_traits).any(|parent| codebase.class_key(*parent) == ancestor)
            })
    }

    /// Records that an object of `class` can exist: the calls already seen on it, or on what it extends or implements,
    /// run its methods, and so does what PHP or plain PHP calls with no call written. A listener of it runs when it
    /// is emitted.
    fn create(&mut self, class: Word) {
        if !self.reach.created.insert(class) {
            return;
        }
        self.visit((class, empty_word()));
        let codebase = self.graph.codebase;
        let Some(metadata) = codebase.get_class_like(class) else {
            return;
        };
        let mut runs: Vec<Word> = vec![word("__construct")];
        for (called, methods) in &self.called {
            if self.is_a(class, *called) {
                runs.extend(methods.iter().copied());
            }
        }
        runs.extend(
            metadata.declaring_method_ids.keys().copied().filter(|method| self.runs_unnamed(metadata, *method)),
        );
        for method in runs {
            self.dispatch(class, method);
        }
        let listeners: Vec<(Word, Word)> = codebase
            .listener_rows()
            .iter()
            .filter(|(_, row)| {
                row.listens.iter().flat_map(class_names).any(|event| self.is_a(class, codebase.class_key(event)))
            })
            .map(|(key, _)| *key)
            .collect();
        for (listener, method) in listeners {
            self.build(listener);
            self.call(listener, method);
        }
    }

    /// Whether `method` of `class` can run with no reference to it: a method PHP calls by its name, or one that
    /// replaces a method of built-in PHP or a plain PHP package, whose code calls it.
    fn runs_unnamed(&self, class: &ClassLikeMetadata, method: Word) -> bool {
        let codebase = self.graph.codebase;
        let name = method.as_bytes().to_ascii_lowercase();
        if name.starts_with(b"__") || matches!(name.as_slice(), b"tostring" | b"equals" | b"hash" | b"getiterator") {
            return true;
        }
        class.overridden_method_ids.get(&method).is_some_and(|overridden| {
            overridden.iter().any(|parent| {
                codebase.get_class_like(parent.get_class_name()).is_some_and(|parent| !parent.flags.is_user_defined())
            })
        })
    }
}

fn definition_hashes(codebase: &CodebaseMetadata) -> HashMap<SymbolIdentifier, u64> {
    let mut hashes = HashMap::default();
    for node in codebase.file_signatures.values().flat_map(|signature| &signature.ast_nodes) {
        let class = codebase.class_key(node.name);
        if node.is_function || codebase.get_class_like(class).is_none() {
            hashes.insert((empty_word(), node.name), node.hash);
            continue;
        }
        hashes.insert((class, empty_word()), node.signature_hash);
        let metadata = codebase.get_class_like(class);
        for member in &node.children {
            let name = match metadata {
                Some(metadata) if member.is_function => metadata.method_key(member.name),
                _ => member.name,
            };
            hashes.insert((class, name), member.hash);
        }
    }

    hashes
}

/// The classes `type` names, its type arguments' and elements' included.
fn class_names(r#type: &TUnion) -> impl Iterator<Item = Word> {
    r#type.get_all_child_nodes().into_iter().filter_map(|node| match node {
        TypeRef::Atomic(TAtomic::Object(TObject::Named(object))) => Some(object.name),
        _ => None,
    })
}
