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
use mago_codex::metadata::function_like::FunctionLikeMetadata;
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
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::Span;
use mago_word::Word;
use mago_word::WordMap;
use mago_word::WordSet;
use mago_word::empty_word;
use mago_word::word;
use rayon::iter::IntoParallelIterator;
use rayon::iter::ParallelIterator;

use crate::code::IssueCode;
use crate::statement::module::Bound;
use crate::statement::module::Dependency;
use crate::statement::module::TestServices;
use crate::statement::module::fake_of;
use crate::statement::module::real_effect;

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
    /// Each real effect the container builds that the test's own module doesn't bind.
    pub unbound: Vec<Unbound>,
}

/// The namespace of the standard library, whose bodies no analysis of a project walks.
const LIBRARY: &[u8] = b"sharp\\";

/// A real effect a test reaches that its own module doesn't bind.
#[derive(Debug)]
pub struct Unbound {
    /// The real implementation, by its key.
    pub effect: Word,
    /// What it is reached through, as the error says it, or `None` when the test class takes it itself.
    pub through: Option<String>,
    /// The namespace of the module that binds it.
    pub module: Word,
}

/// The class whose type argument names the program a test serves, which the container then builds.
const TEST_SERVER: &str = "Sharp\\Testing\\TestServer";

/// The attribute that marks a method as a test.
const TEST_ATTRIBUTE: &[u8] = b"Sharp\\Testing\\Test";

/// What the walk of each test of a codebase found.
#[derive(Debug, Default)]
pub struct Walked {
    pub tests: Vec<TestHash>,
    /// The `real-effect-in-test` error of each real effect a test reaches that its module doesn't bind.
    pub refusals: Vec<Issue>,
}

/// One method marked `[Test]` of a test class the runner creates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestHash {
    /// The class and the method as they are declared, as `App\Tests\CartTests::adds`.
    pub name: String,
    /// The hash of what the test can reach, or `None` for one that reaches a real effect, which always runs.
    pub hash: Option<u64>,
    /// The file that declares the class, which `sharp test` runs it from only when it is one of a test folder.
    pub file: FileId,
    /// Whether its `[Test]` takes arguments, so it has a case for each.
    pub takes_arguments: bool,
}

/// Walks every test of `codebase`.
#[must_use]
pub fn walk_tests(codebase: &CodebaseMetadata, parts: SymbolReferenceParts<'_>) -> Walked {
    let classes: Vec<&ClassLikeMetadata> = codebase
        .class_likes
        .keys()
        .filter_map(|class| codebase.get_class_like(*class))
        .filter(|class| !class.flags.is_abstract() && codebase.is_test_class(class.name))
        .collect();
    if classes.is_empty() {
        return Walked::default();
    }
    let graph = ReferenceGraph::new(codebase, parts);
    // Each class is walked on its own, and every build walks them all, so the walks share the threads. A class's
    // tests stand in one file, so they share its services.
    let each: Vec<(Option<TestHash>, Vec<Issue>)> = classes
        .into_par_iter()
        .flat_map_iter(|class| {
            let services = TestServices::new(codebase, Some(class.span.file_id));
            let graph = &graph;
            class
                .declaring_method_ids
                .iter()
                .filter_map(|(method, declaring)| {
                    let metadata = codebase.get_method(declaring.get_class_name(), declaring.get_method_name())?;
                    let test = metadata
                        .attributes
                        .iter()
                        .find(|attribute| attribute.name.as_bytes().eq_ignore_ascii_case(TEST_ATTRIBUTE))?;

                    let (test, refusals) =
                        test_of(graph, &services, class, *method, metadata, !test.arguments.is_empty());
                    // The runner calls public methods alone, and a test that reaches what it can't get is refused
                    // whether it runs or not.
                    let runs = metadata.method_metadata.as_ref().is_some_and(|method| method.visibility.is_public());

                    Some((runs.then_some(test), refusals))
                })
                .collect::<Vec<_>>()
        })
        .collect();
    let mut walked = Walked::default();
    for (test, refusals) in each {
        walked.tests.extend(test);
        walked.refusals.extend(refusals);
    }
    walked.tests.sort_by(|left, right| left.name.cmp(&right.name));
    walked.refusals.sort_by(|left, right| left.message.cmp(&right.message));

    walked
}

/// The test `method` of `class`, which `metadata` declares, with the hash of what it reaches and its refusals.
fn test_of<'codebase>(
    graph: &ReferenceGraph<'codebase>,
    services: &TestServices<'codebase>,
    class: &ClassLikeMetadata,
    method: Word,
    metadata: &FunctionLikeMetadata,
    takes_arguments: bool,
) -> (TestHash, Vec<Issue>) {
    let codebase = graph.codebase;
    let declared = metadata.original_name;
    let reach = graph.walk(services, codebase.class_key(class.name), method);
    let real = reach
        .created
        .iter()
        .filter_map(|created| codebase.get_class_like(*created))
        .any(|created| real_effect(codebase, created).is_some())
        || reach.symbols.iter().any(|(class, member)| may_have_any_effect(codebase, *class, *member));
    let refusals = metadata.name_span.map_or_else(Vec::new, |at| {
        let test = format!("{}.{declared}", short_name(class.original_name));

        reach.unbound.iter().map(|unbound| refusal(codebase, &test, at, unbound)).collect()
    });
    let hash = (!real).then(|| graph.fingerprint(&reach));
    if std::env::var_os("SHARP_REACH_DUMP").is_some() {
        for refusal in &refusals {
            eprintln!("DUMP refuse {:?} {:?} {:?}", refusal.message, refusal.notes, refusal.help);
        }
        eprintln!("DUMP reach {}::{declared} {real} {:x}", class.original_name, graph.fingerprint(&reach));
    }

    let name = format!("{}::{declared}", class.original_name);

    (TestHash { name, hash, file: class.span.file_id, takes_arguments }, refusals)
}

/// The error that refuses `test`, declared at `at`, for reaching `unbound`.
fn refusal(codebase: &CodebaseMetadata, test: &str, at: Span, unbound: &Unbound) -> Issue {
    let class = codebase.get_class_like(unbound.effect);
    let effect = short_name(class.map_or(unbound.effect, |class| class.original_name));
    let help = match class.and_then(|class| fake_of(codebase, class)) {
        Some(fake) => format!("Bind `{fake}` in the test module, or `{effect}` to test against the real one."),
        None => format!("Bind `{effect}` in the test module to test against the real one."),
    };
    let through = unbound.through.as_ref().map(|through| format!(", through {through}")).unwrap_or_default();
    let module = namespace_as_written(codebase, unbound.module);

    Issue::error(format!("`{test}` reaches the real `{effect}`{through}."))
        .with_code(IssueCode::RealEffectInTest.as_str())
        .with_annotation(Annotation::primary(at).with_message("A real effect is reached."))
        .with_note(format!("`{module}`'s module binds it, and a test runs on what its own module binds."))
        .with_help(help)
}

/// The last part of the full name `name`.
fn short_name(name: Word) -> String {
    let name = String::from_utf8_lossy(name.as_bytes()).into_owned();

    name.rsplit('\\').next().unwrap_or(&name).to_owned()
}

/// The namespace a module keeps in lowercase, as a class it declares writes it, in PHP#'s dotted form.
fn namespace_as_written(codebase: &CodebaseMetadata, namespace: Word) -> String {
    let lowercase = namespace.as_bytes();
    let written = codebase
        .class_likes
        .keys()
        .filter_map(|class| codebase.get_class_like(*class))
        .filter_map(|class| {
            let name = class.original_name.as_bytes();
            let start = name.get(..lowercase.len())?;

            (start.eq_ignore_ascii_case(lowercase) && name.get(lowercase.len()) == Some(&b'\\')).then_some(start)
        })
        .min()
        .unwrap_or(lowercase);

    String::from_utf8_lossy(written).replace('\\', ".")
}

/// The references of an analysis by where each is made, built once and walked from any test.
pub struct ReferenceGraph<'codebase> {
    codebase: &'codebase CodebaseMetadata,
    references: HashMap<SymbolIdentifier, Vec<(SymbolIdentifier, SymbolReferenceKind)>>,
    /// What a member of a class references, by the class: the analysis records a class it names on its class too.
    by_members: HashSet<(Word, SymbolIdentifier)>,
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

        let by_members = references
            .iter()
            .filter(|((class, member), _)| *class != empty_word() && *member != empty_word())
            .flat_map(|((class, _), targets)| targets.iter().map(|(target, _)| (*class, *target)))
            .collect();

        Self { codebase, references, by_members, definitions: definition_hashes(codebase) }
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

        self.walk(&TestServices::new(self.codebase, file), class, method)
    }

    /// [`Self::reach`] with the services of the class's file.
    fn walk(&self, services: &TestServices<'codebase>, class: Word, method: Word) -> Reach {
        let mut walk = Walk {
            graph: self,
            services,
            reach: Reach::default(),
            pending: Vec::new(),
            called: WordMap::default(),
            built: WordSet::default(),
        };
        walk.build(class, None);
        // The method may be a parent's, which the runner calls on an object of `class`.
        walk.dispatch(class, method);
        while let Some(symbol) = walk.pending.pop() {
            walk.follow(symbol);
        }

        walk.reach
    }
}

struct Walk<'graph, 'codebase> {
    graph: &'graph ReferenceGraph<'codebase>,
    services: &'graph TestServices<'codebase>,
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
        let references = graph.references.get(&symbol).map(Vec::as_slice).unwrap_or_default();
        let (from, within) = symbol;
        for (target, kind) in references {
            let (class, member) = *target;
            self.visit(*target);
            if class == empty_word() {
                continue;
            }
            if member == empty_word() {
                // What a member names is followed from the member, when the test reaches it.
                let echo = within == empty_word() && graph.by_members.contains(&(from, *target));
                if *kind == SymbolReferenceKind::Body && !echo {
                    // A class a body constructs by hand takes what the body hands it, unless the body serves it too.
                    let by_hand =
                        references.iter().any(|((other, name), _)| *other == class && *name == word("__construct"))
                            && !references.iter().any(|((other, _), _)| *other == word(TEST_SERVER));
                    let served = references.iter().any(|((other, _), _)| *other == word(TEST_SERVER));
                    self.named(class, by_hand, served);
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
    fn named(&mut self, class: Word, by_hand: bool, served: bool) {
        let codebase = self.graph.codebase;
        let Some(metadata) = codebase.get_class_like(class) else {
            return;
        };
        if metadata.declaring_method_ids.contains_key(&word(PROGRAM_ENTRY)) {
            if by_hand {
                return;
            }
            let name = short_name(metadata.original_name);
            let through = if served { format!("`TestServer<{name}>` and `{name}`") } else { format!("`{name}`") };
            self.build(class, Some(through));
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

    /// Creates `class` as the container does, with the services its main constructor takes. `entry` says how the test
    /// gets to a class it did not start from.
    fn build(&mut self, class: Word, entry: Option<String>) {
        self.create(class);
        if !self.built.insert(class) {
            return;
        }
        let Some(metadata) = self.graph.codebase.get_class_like(class) else {
            return;
        };
        for dependency in self.services.dependencies(metadata) {
            match dependency {
                Dependency::Class(one, bound) => {
                    let one = self.graph.codebase.class_key(one);
                    self.takes(one, bound, entry.as_deref());
                    self.create(one);
                }
                Dependency::Expression(lambda, bound) => {
                    let graph = self.graph;
                    for ((made, member), _) in graph.references.get(&(empty_word(), lambda)).into_iter().flatten() {
                        if *member == word("__construct") {
                            self.takes(*made, bound, entry.as_deref());
                        }
                    }
                    self.visit((empty_word(), lambda));
                }
                Dependency::Module(file) => {
                    self.reach.modules.insert(file);
                }
            }
        }
    }

    /// Records the real effect the container builds when `class` is one the test's own module doesn't bind.
    fn takes(&mut self, class: Word, bound: Bound, entry: Option<&str>) {
        let codebase = self.graph.codebase;
        if bound.by_test || codebase.get_class_like(class).and_then(|class| real_effect(codebase, class)).is_none() {
            return;
        }
        if self.reach.unbound.iter().any(|unbound| unbound.effect == class) {
            return;
        }
        let through =
            entry.map(str::to_owned).or_else(|| bound.holder.map(|holder| format!("`{}`", short_name(holder))));
        self.reach.unbound.push(Unbound { effect: class, through, module: bound.module });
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
            let event = short_name(metadata.original_name);
            let name = codebase.get_class_like(listener).map_or(listener, |listener| listener.original_name);
            self.build(listener, Some(format!("`{event}`'s listener `{}`", short_name(name))));
            self.call(listener, method);
        }
    }

    /// Whether `method` of `class` can run with no reference to it: a method PHP calls by its name, or one that
    /// replaces a method of built-in PHP, a plain PHP package or the standard library, whose code calls it.
    fn runs_unnamed(&self, class: &ClassLikeMetadata, method: Word) -> bool {
        let codebase = self.graph.codebase;
        let name = method.as_bytes().to_ascii_lowercase();
        if name.starts_with(b"__") || matches!(name.as_slice(), b"tostring" | b"equals" | b"hash" | b"getiterator") {
            return true;
        }
        class.overridden_method_ids.get(&method).is_some_and(|overridden| {
            overridden.iter().any(|parent| {
                codebase
                    .get_class_like(parent.get_class_name())
                    .is_some_and(|parent| !parent.flags.is_user_defined() || is_of_the_library(parent.original_name))
            })
        })
    }
}

/// Whether the project declares `member` of `class` with `extern … uses any`, so running it may reach anything. The
/// compiler knows what each such line of the standard library does.
fn may_have_any_effect(codebase: &CodebaseMetadata, class: Word, member: Word) -> bool {
    // A class named with no member runs nothing of it.
    if (!class.is_empty() && member.is_empty()) || is_of_the_library(class) {
        return false;
    }

    codebase.extern_of(class, member).is_some_and(|declaration| declaration.uses_any)
}

fn is_of_the_library(name: Word) -> bool {
    name.as_bytes().get(..LIBRARY.len()).is_some_and(|start| start.eq_ignore_ascii_case(LIBRARY))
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
