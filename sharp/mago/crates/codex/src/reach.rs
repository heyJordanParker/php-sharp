//! What running a method can reach, by rapid type analysis: a call through an interface or an open class reaches only
//! the classes reached code creates.

use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_word::Word;
use mago_word::WordMap;
use mago_word::WordSet;
use mago_word::empty_word;
use mago_word::word;

use crate::identifier::method::MethodIdentifier;
use crate::metadata::CodebaseMetadata;
use crate::reference::ReferenceOrigin;
use crate::reference::SymbolReferenceKind;
use crate::reference::SymbolReferenceParts;
use crate::symbol::SymbolIdentifier;

/// Every declaration running the roots can reach, and every class it can create.
#[derive(Debug, Default)]
pub struct Reach {
    /// Each reached class-like, function or member, as the references name it.
    pub symbols: HashSet<SymbolIdentifier>,
    /// Each class-like an object of which reached code can create.
    pub created: WordSet,
}

/// The references of an analysis by where each is made, built once and walked from any roots.
pub struct ReferenceGraph<'codebase> {
    codebase: &'codebase CodebaseMetadata,
    references: HashMap<SymbolIdentifier, Vec<(SymbolIdentifier, SymbolReferenceKind)>>,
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

        Self { codebase, references }
    }

    /// Everything running each of `roots`, a method of a class that is created for it, can reach.
    #[must_use]
    pub fn reach(&self, roots: &[SymbolIdentifier]) -> Reach {
        let mut walk = Walk { graph: self, reach: Reach::default(), pending: Vec::new(), called: WordMap::default() };
        for (class, method) in roots {
            walk.create(*class);
            walk.visit((*class, *method));
        }
        while let Some(symbol) = walk.pending.pop() {
            walk.follow(symbol);
        }

        walk.reach
    }
}

struct Walk<'graph, 'codebase> {
    graph: &'graph ReferenceGraph<'codebase>,
    reach: Reach,
    pending: Vec<SymbolIdentifier>,
    /// The methods called on each class-like, so a class created later runs its own.
    called: WordMap<WordSet>,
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
            if class == empty_word() || member == empty_word() {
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
    /// run its methods, and so does what PHP or plain PHP calls with no call written.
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
        runs.extend(metadata.declaring_method_ids.keys().copied().filter(|method| self.runs_unnamed(class, *method)));
        for method in runs {
            self.dispatch(class, method);
        }
    }

    /// Whether `method` of `class` can run with no reference to it: a method PHP calls by its name, or one that
    /// replaces a method of built-in PHP or a plain PHP package, whose code calls it.
    fn runs_unnamed(&self, class: Word, method: Word) -> bool {
        let codebase = self.graph.codebase;
        let name = method.as_bytes().to_ascii_lowercase();
        if name.starts_with(b"__") || matches!(name.as_slice(), b"tostring" | b"equals" | b"hash" | b"getiterator") {
            return true;
        }
        codebase.get_class_like(class).and_then(|class| class.overridden_method_ids.get(&method)).is_some_and(
            |overridden| {
                overridden.iter().any(|parent| {
                    codebase
                        .get_class_like(parent.get_class_name())
                        .is_some_and(|parent| !parent.flags.is_user_defined())
                })
            },
        )
    }
}
