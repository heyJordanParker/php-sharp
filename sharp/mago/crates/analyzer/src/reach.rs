//! What running a test can reach.
//!
//! It is rapid type analysis: a call through an interface or an open class reaches only the classes reached code
//! creates, and a class the container builds takes the services its modules bind.

use std::hash::DefaultHasher;
use std::hash::Hash;
use std::hash::Hasher;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::PoisonError;

use mago_codex::identifier::method::MethodIdentifier;
use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::class_like::ClassLikeMetadata;
use mago_codex::metadata::function_like::FunctionLikeMetadata;
use mago_codex::metadata::module::ModuleKind;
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

use crate::code::IssueCode;
use crate::statement::module::Bound;
use crate::statement::module::Dependency;
use crate::statement::module::TestServices;
use crate::statement::module::fake_of;
use crate::statement::module::real_binding;
use crate::statement::module::real_effect;

/// The method that makes a class a program, which the container builds.
const PROGRAM_ENTRY: &str = "main";

/// Every declaration running a test can reach, and every class it can create, by their numbers in the graph.
#[derive(Debug, Clone)]
pub struct Reach {
    /// Each reached class-like, function or member.
    declarations: Bits,
    /// Each class-like an object of which reached code can create.
    created: Bits,
    /// Whether it reaches something that may do anything and that no declaration names.
    any_effect: bool,
    /// Each module file whose binding serves a class the container builds.
    pub modules: HashSet<FileId>,
    /// Each real effect the container builds that the test's own module doesn't bind.
    pub unbound: Vec<Unbound>,
}

/// A set of numbers below the length it is made with, one bit each.
#[derive(Debug, Clone)]
struct Bits(Vec<u64>);

impl Bits {
    fn new(length: usize) -> Self {
        Self(vec![0; length.div_ceil(64)])
    }

    /// Adds `number`, and says whether the set didn't hold it.
    fn insert(&mut self, number: u32) -> bool {
        let word = &mut self.0[number as usize / 64];
        let bit = 1 << (number % 64);
        let added = *word & bit == 0;
        *word |= bit;

        added
    }

    /// The numbers the set holds, from the lowest.
    fn iter(&self) -> impl Iterator<Item = u32> {
        Self::numbers(self.0.iter().copied())
    }

    /// The numbers the set holds and `before`, a set of the same length, doesn't.
    fn iter_beside(&self, before: &Self) -> impl Iterator<Item = u32> {
        Self::numbers(self.0.iter().zip(&before.0).map(|(word, before)| word & !before))
    }

    fn numbers(words: impl Iterator<Item = u64>) -> impl Iterator<Item = u32> {
        words.zip((0u32..).step_by(64)).flat_map(|(word, first)| {
            std::iter::successors((word != 0).then_some(word), |rest| {
                let rest = rest & (rest - 1);

                (rest != 0).then_some(rest)
            })
            .map(move |rest| first + rest.trailing_zeros())
        })
    }
}

/// The namespace of the standard library, whose bodies no analysis of a project walks.
const LIBRARY: &[u8] = b"sharp\\";

/// A real effect a test reaches that its own module doesn't bind.
#[derive(Debug, Clone)]
pub struct Unbound {
    /// The real implementation, by its key.
    pub effect: Word,
    /// The line a test module writes to run on it.
    pub binding: String,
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
#[derive(Debug, Default, Clone)]
pub struct Walked {
    pub tests: Vec<TestHash>,
    /// The `real-effect-in-test` error of each real effect a test reaches that its module doesn't bind.
    pub refusals: Vec<Issue>,
}

/// One method marked `[Test]` of a test class the runner creates.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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
    // Only a class that declares a test or inherits one is a test class, so no other class-like is read.
    let classes: Vec<&ClassLikeMetadata> = codebase
        .class_likes_with_method_attribute(word(TEST_ATTRIBUTE))
        .iter()
        .filter_map(|class| codebase.get_class_like(*class))
        .filter(|class| !class.flags.is_abstract() && codebase.is_test_class(class.name))
        .collect();
    if classes.is_empty() {
        return Walked::default();
    }
    let graph = ReferenceGraph::new(codebase, parts);
    // Every build walks them all, so the walks share the threads. Each class is a job of its own, so a thread of the
    // build that takes one while it waits is soon back at the build.
    let each: Vec<OnceLock<Vec<WalkedTest>>> = classes.iter().map(|_| OnceLock::new()).collect();
    rayon::in_place_scope(|scope| {
        for (class, walked) in classes.into_iter().zip(&each) {
            let graph = &graph;
            scope.spawn(move |_| {
                let _ = walked.set(tests_of(graph, class));
            });
        }
    });
    let each = each.into_iter().filter_map(OnceLock::into_inner).flatten();
    let mut walked = Walked::default();
    for (test, refusals) in each {
        walked.tests.extend(test);
        walked.refusals.extend(refusals);
    }
    walked.tests.sort_by(|left, right| left.name.cmp(&right.name));
    walked.refusals.sort_by(|left, right| left.message.cmp(&right.message));

    walked
}

/// A test the runner calls, when it does, and the refusals of its method.
type WalkedTest = (Option<TestHash>, Vec<Issue>);

/// Each test of `class`. They stand in one file, so they share its services, and what creating the class reaches.
fn tests_of(graph: &ReferenceGraph<'_>, class: &ClassLikeMetadata) -> Vec<WalkedTest> {
    let codebase = graph.codebase;
    let services = graph.services(class.span.file_id);
    let built = Built::of(graph.built(&services, codebase.class_key(class.name)));

    class
        .declaring_method_ids
        .iter()
        .filter_map(|(method, declaring)| {
            let metadata = codebase.get_method(declaring.get_class_name(), declaring.get_method_name())?;
            let test = metadata
                .attributes
                .iter()
                .find(|attribute| attribute.name.as_bytes().eq_ignore_ascii_case(TEST_ATTRIBUTE))?;

            let (test, refusals) = test_of(graph, &built, class, *method, metadata, !test.arguments.is_empty());
            // The runner calls public methods alone, and a test that reaches what it can't get is refused whether it
            // runs or not.
            let runs = metadata.method_metadata.as_ref().is_some_and(|method| method.visibility.is_public());

            Some((runs.then_some(test), refusals))
        })
        .collect()
}

/// The walk of what creating a test class reaches, with what each of its tests needs of that reach, so a test looks only
/// at what it reaches beside it.
struct Built<'graph, 'codebase> {
    walk: Walk<'graph, 'codebase>,
    hashes: Hashes,
    real: bool,
}

impl<'graph, 'codebase> Built<'graph, 'codebase> {
    fn of(walk: Walk<'graph, 'codebase>) -> Self {
        let hashes = walk.graph.hashes(walk.reach.declarations.iter());
        let real = walk.graph.is_real(&walk.reach, walk.reach.created.iter(), walk.reach.declarations.iter());

        Self { walk, hashes, real }
    }
}

/// The hashes of declarations, added up, which no order of them changes.
#[derive(Clone, Copy, Default)]
struct Hashes {
    count: u64,
    sum: u64,
}

impl Hashes {
    fn with(self, other: Self) -> Self {
        Self { count: self.count + other.count, sum: self.sum.wrapping_add(other.sum) }
    }
}

/// The test `method` of `class`, which `metadata` declares, with the hash of what it reaches and its refusals.
fn test_of<'codebase>(
    graph: &ReferenceGraph<'codebase>,
    built: &Built<'_, 'codebase>,
    class: &ClassLikeMetadata,
    method: Word,
    metadata: &FunctionLikeMetadata,
    takes_arguments: bool,
) -> (TestHash, Vec<Issue>) {
    let codebase = graph.codebase;
    let declared = metadata.original_name;
    let reach = built.walk.clone().to(codebase.class_key(class.name), method);
    let before = &built.walk.reach;
    let declarations = || reach.declarations.iter_beside(&before.declarations);
    let real = built.real || graph.is_real(&reach, reach.created.iter_beside(&before.created), declarations());
    let refusals = metadata.name_span.map_or_else(Vec::new, |at| {
        let test = format!("{}.{declared}", short_name(class.original_name));

        reach.unbound.iter().map(|unbound| refusal(codebase, &test, at, unbound)).collect()
    });
    let hash = (!real).then(|| graph.fingerprint_of(&reach, built.hashes.with(graph.hashes(declarations()))));

    let name = format!("{}::{declared}", class.original_name);

    (TestHash { name, hash, file: class.span.file_id, takes_arguments }, refusals)
}

/// The error that refuses `test`, declared at `at`, for reaching `unbound`.
fn refusal(codebase: &CodebaseMetadata, test: &str, at: Span, unbound: &Unbound) -> Issue {
    let class = codebase.get_class_like(unbound.effect);
    let effect = short_name(class.map_or(unbound.effect, |class| class.original_name));
    let binding = &unbound.binding;
    let help = match class.and_then(|class| fake_of(codebase, class)) {
        Some(fake) => {
            format!("Bind `{fake}` in the test module, or write `{binding}` there to test against the real one.")
        }
        None => format!("Write `{binding}` in the test module to test against the real one."),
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
///
/// It numbers each declaration and each class-like, so a walk marks what it reached with one bit each.
pub struct ReferenceGraph<'codebase> {
    codebase: &'codebase CodebaseMetadata,
    declarations: Vec<Declaration>,
    numbers: HashMap<SymbolIdentifier, u32>,
    references: References,
    /// What a member of a class references, by the class: the analysis records a class it names on its class too.
    by_members: HashSet<(Word, SymbolIdentifier)>,
    classes: Vec<Class>,
    class_numbers: WordMap<u32>,
    /// The methods that listen, spec section 21, in the order the codebase keeps them.
    listeners: Vec<Listener>,
    /// The listeners of each event class-like, as their places in `listeners`.
    listening: HashMap<u32, Vec<usize>>,
    /// What the container builds for each class-like, by the test file whose module serves it, so the tests that
    /// share their services work it out once.
    dependencies: Mutex<Dependencies<'codebase>>,
}

/// What each declaration references, and how.
type References = HashMap<SymbolIdentifier, Vec<(SymbolIdentifier, SymbolReferenceKind)>>;

type Dependencies<'codebase> = HashMap<(Option<FileId>, u32), Arc<Vec<Dependency<'codebase>>>>;

/// A class-like, function or member. What a walk needs of it beside its name and hash is worked out when a walk first
/// needs it, so a walk reads only what its tests reach.
struct Declaration {
    name: SymbolIdentifier,
    /// The number of its class-like, or `None` for one of no class-like.
    class: Option<u32>,
    /// A member's hash covers its body, and a class-like's only its declaration. `None` for one no file declares.
    hash: Option<u64>,
    /// Whether running it may reach anything.
    any_effect: OnceLock<bool>,
    /// What runs when it is called on its class-like, or `None` for one that is no member.
    runs: OnceLock<Option<Runs>>,
    references: OnceLock<Vec<Edge>>,
    /// The hash of its name and its hash, which every test that reaches it takes.
    named_hash: OnceLock<Option<u64>>,
}

impl Declaration {
    fn named_hash(&self) -> Option<u64> {
        *self.named_hash.get_or_init(|| {
            let mut hasher = DefaultHasher::new();
            (self.name.0.as_bytes(), self.name.1.as_bytes(), self.hash?).hash(&mut hasher);

            Some(hasher.finish())
        })
    }
}

/// One reference a body or a signature makes.
struct Edge {
    target: u32,
    does: Does,
}

/// What following a reference does, besides reaching its target.
enum Does {
    Nothing,
    /// A body names the target class-like itself.
    Names {
        by_hand: bool,
        served: bool,
    },
    /// Calls the target on its class-like, after it creates an object of it when `creates`.
    Calls {
        creates: bool,
    },
}

/// What a method call runs.
#[derive(Clone, Copy)]
enum Runs {
    Declaration(u32),
    /// Something no declaration names, and whether it may reach anything.
    Unnamed {
        any_effect: bool,
    },
}

struct Class {
    name: Word,
    /// The number of the class-like's own declaration.
    declaration: u32,
    facts: OnceLock<Option<Facts>>,
}

/// What a walk needs of a class-like, worked out when a walk first needs it.
struct Facts {
    original_name: Word,
    /// Each class, interface and trait above it.
    ancestors: Vec<u32>,
    /// What runs when an object of it can exist: its constructor, and what PHP or plain PHP calls with no call written.
    on_create: Vec<Runs>,
    /// Each class-like a value of it made from data holds: a tagged class's variants and its properties' classes.
    holds: Vec<u32>,
    /// Whether it is a program the container builds.
    program: bool,
    interface: bool,
    real_effect: bool,
}

struct Listener {
    class: u32,
    method: u32,
}

/// The services of one test class, and the file whose test module serves them.
struct Served<'codebase> {
    services: TestServices<'codebase>,
    module: Option<FileId>,
}

/// Numbers names in the order they come, each once.
#[derive(Default)]
struct Numbers {
    names: Vec<SymbolIdentifier>,
    numbers: HashMap<SymbolIdentifier, u32>,
}

impl Numbers {
    fn add(&mut self, name: SymbolIdentifier) {
        let next = u32::try_from(self.names.len()).unwrap_or(u32::MAX);
        if *self.numbers.entry(name).or_insert(next) == next {
            self.names.push(name);
        }
    }
}

/// What each declaration of `parts` references.
fn references_of(parts: SymbolReferenceParts<'_>) -> References {
    let mut references = References::default();
    parts.for_each_reference(|origin, target, kind| {
        // An override names what it replaces and a return value's use names its function: neither runs it.
        if let ReferenceOrigin::Symbol(from) = origin
            && !matches!(kind, SymbolReferenceKind::OverriddenMember | SymbolReferenceKind::FunctionLikeReturn)
        {
            references.entry(from).or_default().push((target, kind));
        }
    });

    references
}

/// Each method of `codebase` that listens, with the event classes it listens to.
fn listening_rows_of(codebase: &CodebaseMetadata) -> Vec<((Word, Word), Vec<Word>)> {
    codebase
        .listener_rows()
        .iter()
        .map(|(key, row)| {
            (*key, row.listens.iter().flat_map(class_names).map(|event| codebase.class_key(event)).collect())
        })
        .collect()
}

impl<'codebase> ReferenceGraph<'codebase> {
    #[must_use]
    pub fn new(codebase: &'codebase CodebaseMetadata, parts: SymbolReferenceParts<'_>) -> Self {
        let ((references, by_members), (definitions, listening_rows)) = rayon::join(
            || {
                let references = references_of(parts);
                let by_members: HashSet<(Word, SymbolIdentifier)> = references
                    .iter()
                    .filter(|((class, member), _)| *class != empty_word() && *member != empty_word())
                    .flat_map(|((class, _), targets)| targets.iter().map(|(target, _)| (*class, *target)))
                    .collect();

                (references, by_members)
            },
            || (definition_hashes(codebase), listening_rows_of(codebase)),
        );

        let mut numbers = Numbers::default();
        definitions.keys().for_each(|name| numbers.add(*name));
        for (name, targets) in &references {
            numbers.add(*name);
            targets.iter().for_each(|(target, _)| numbers.add(*target));
        }
        listening_rows.iter().for_each(|(key, _)| numbers.add(*key));
        // A class-like has the method where it declares one or stands below a class-like that does.
        let program_entry = word(PROGRAM_ENTRY);
        let declaring = codebase.function_likes.keys().filter(|(_, member)| *member == program_entry);
        for class in declaring.map(|(class, _)| *class).filter(|class| *class != empty_word()) {
            let below = codebase.all_class_like_descendants.get(&class).into_iter().flatten().copied();
            for name in std::iter::once(class).chain(below) {
                let has_the_method = codebase
                    .class_likes
                    .get(&name)
                    .is_some_and(|class| class.declaring_method_ids.contains_key(&program_entry));
                if has_the_method {
                    numbers.add((name, program_entry));
                }
            }
        }
        let mut class_names_used: WordSet = codebase.class_likes.keys().copied().collect();
        class_names_used.extend(numbers.names.iter().map(|(class, _)| *class).filter(|class| *class != empty_word()));
        class_names_used.extend(listening_rows.iter().flat_map(|(_, events)| events.iter().copied()));
        class_names_used.iter().for_each(|class| numbers.add((*class, empty_word())));

        let Numbers { names, numbers } = numbers;
        let classes: Vec<Class> = names
            .iter()
            .zip(0u32..)
            .filter(|((class, member), _)| *class != empty_word() && *member == empty_word())
            .map(|((name, _), declaration)| Class { name: *name, declaration, facts: OnceLock::new() })
            .collect();
        let class_numbers: WordMap<u32> = classes.iter().map(|class| class.name).zip(0u32..).collect();

        let declarations = names
            .iter()
            .map(|name| Declaration {
                name: *name,
                class: class_numbers.get(&name.0).copied(),
                hash: definitions.get(name).copied(),
                any_effect: OnceLock::new(),
                runs: OnceLock::new(),
                references: OnceLock::new(),
                named_hash: OnceLock::new(),
            })
            .collect();

        let listeners: Vec<Listener> = listening_rows
            .iter()
            .map(|(key, _)| Listener { class: class_numbers[&key.0], method: numbers[key] })
            .collect();
        let mut listening: HashMap<u32, Vec<usize>> = HashMap::default();
        for (place, (_, events)) in listening_rows.iter().enumerate() {
            for event in events {
                listening.entry(class_numbers[event]).or_default().push(place);
            }
        }

        Self {
            codebase,
            declarations,
            numbers,
            references,
            by_members,
            classes,
            class_numbers,
            listeners,
            listening,
            dependencies: Mutex::default(),
        }
    }

    fn any_effect(&self, declaration: u32) -> bool {
        let declaration = &self.declarations[declaration as usize];
        let (class, member) = declaration.name;

        *declaration.any_effect.get_or_init(|| may_have_any_effect(self.codebase, class, member))
    }

    fn runs(&self, declaration: u32) -> Option<Runs> {
        let declaration = &self.declarations[declaration as usize];
        let (class, member) = declaration.name;

        *declaration.runs.get_or_init(|| {
            (class != empty_word() && member != empty_word()).then(|| runs(self.codebase, &self.numbers, class, member))
        })
    }

    fn references(&self, declaration: u32) -> &[Edge] {
        let declaration = &self.declarations[declaration as usize];

        declaration.references.get_or_init(|| {
            let references = self.references.get(&declaration.name).map_or(&[][..], Vec::as_slice);

            edges(self.codebase, declaration.name, references, &self.by_members, &self.numbers)
        })
    }

    /// One hash of everything `reach` holds, the same as long as none of it changes, wherever it sits in its file.
    #[must_use]
    pub fn fingerprint(&self, reach: &Reach) -> u64 {
        self.fingerprint_of(reach, self.hashes(reach.declarations.iter()))
    }

    /// The hashes of what `declarations` declare.
    fn hashes(&self, declarations: impl Iterator<Item = u32>) -> Hashes {
        declarations
            .filter_map(|number| self.declarations[number as usize].named_hash())
            .fold(Hashes::default(), |hashes, hash| hashes.with(Hashes { count: 1, sum: hash }))
    }

    /// Whether what `reach` holds may do anything, or a real effect, as far as `created`, its classes, and
    /// `declarations`, its declarations, say.
    fn is_real(
        &self,
        reach: &Reach,
        mut created: impl Iterator<Item = u32>,
        mut declarations: impl Iterator<Item = u32>,
    ) -> bool {
        reach.any_effect
            || created.any(|class| self.facts(class).is_some_and(|facts| facts.real_effect))
            || declarations.any(|declaration| self.any_effect(declaration))
    }

    /// [`Self::fingerprint`] of `reach`, whose declarations have `hashes`.
    fn fingerprint_of(&self, reach: &Reach, hashes: Hashes) -> u64 {
        let mut modules: Vec<u64> = reach
            .modules
            .iter()
            .filter_map(|file| self.codebase.get_file_signature(file).map(|signature| signature.hash))
            .collect();
        modules.sort_unstable();
        let mut hasher = DefaultHasher::new();
        for module in modules {
            hasher.write_u64(module);
        }
        // Another build may number the declarations otherwise.
        hasher.write_u64(hashes.count);
        hasher.write_u64(hashes.sum);

        hasher.finish()
    }

    /// The declarations `reach` holds, as the references name them, in no order.
    pub fn symbols(&self, reach: &Reach) -> impl Iterator<Item = SymbolIdentifier> {
        reach.declarations.iter().map(|number| self.declarations[number as usize].name)
    }

    /// Everything the test `method` of the class keyed `class` can reach, with the services its file's test module,
    /// or else the base modules, give it.
    #[must_use]
    pub fn reach(&self, class: Word, method: Word) -> Reach {
        let file = self.codebase.get_class_like(class).map(|class| class.span.file_id);
        let services = match file {
            Some(file) => self.services(file),
            None => Served { services: TestServices::new(self.codebase, None), module: None },
        };

        self.built(&services, class).to(class, method)
    }

    fn services(&self, file: FileId) -> Served<'codebase> {
        let module = self
            .codebase
            .modules
            .iter()
            .any(|module| module.kind == ModuleKind::Test && module.span.file_id == file)
            .then_some(file);

        Served { services: TestServices::new(self.codebase, module), module }
    }

    /// The walk of everything the container reaches when it creates the class keyed `class` with `services`, those of
    /// its file, which the walk of each of its tests goes on from.
    fn built<'graph>(&'graph self, services: &'graph Served<'codebase>, class: Word) -> Walk<'graph, 'codebase> {
        let mut walk = Walk {
            graph: self,
            services,
            reach: Reach {
                declarations: Bits::new(self.declarations.len()),
                created: Bits::new(self.classes.len()),
                any_effect: false,
                modules: HashSet::default(),
                unbound: Vec::new(),
            },
            pending: Vec::new(),
            called: Bits::new(self.declarations.len()),
            called_on: HashMap::default(),
            created_under: HashMap::default(),
            built: Bits::new(self.classes.len()),
            expanded: Bits::new(self.classes.len()),
        };
        if let Some(&number) = self.class_numbers.get(&class) {
            walk.build(number, None);
        }
        walk.finish();

        walk
    }

    fn facts(&self, class: u32) -> Option<&Facts> {
        let class = &self.classes[class as usize];

        class.facts.get_or_init(|| self.gather(class.name)).as_ref()
    }

    fn gather(&self, class: Word) -> Option<Facts> {
        let codebase = self.codebase;
        let metadata = codebase.get_class_like(class)?;
        let number = |name: Word| self.class_numbers.get(&codebase.class_key(name)).copied();
        let ancestors = metadata
            .all_parent_classes
            .iter()
            .chain(&metadata.all_parent_interfaces)
            .chain(&metadata.used_traits)
            .filter_map(|parent| number(*parent))
            .collect();
        let unnamed =
            metadata.declaring_method_ids.keys().copied().filter(|method| runs_unnamed(codebase, metadata, *method));
        let on_create = std::iter::once(word("__construct"))
            .chain(unnamed)
            .map(|method| runs(codebase, &self.numbers, class, method))
            .collect();
        let mut holds: Vec<u32> = Vec::new();
        if metadata.is_tagged() {
            holds.extend(codebase.get_all_descendants(class).into_iter().filter_map(number));
        }
        for property in metadata.properties.values() {
            if let Some(r#type) = &property.type_metadata {
                holds.extend(class_names(&r#type.type_union).filter_map(number));
            }
        }

        Some(Facts {
            original_name: metadata.original_name,
            ancestors,
            on_create,
            holds,
            program: metadata.declaring_method_ids.contains_key(&word(PROGRAM_ENTRY)),
            interface: metadata.kind.is_interface(),
            real_effect: real_effect(codebase, metadata).is_some(),
        })
    }
}

/// What runs when `method` is called on an object of `class`.
fn runs(codebase: &CodebaseMetadata, numbers: &HashMap<SymbolIdentifier, u32>, class: Word, method: Word) -> Runs {
    let declaring = codebase.get_declaring_method_identifier(&MethodIdentifier::new(class, method));
    let owner = codebase.class_key(declaring.get_class_name());
    let method = declaring.get_method_name();

    match numbers.get(&(owner, method)) {
        Some(&number) => Runs::Declaration(number),
        None => Runs::Unnamed { any_effect: may_have_any_effect(codebase, owner, method) },
    }
}

/// What each of `references`, which `from` makes, does when a walk follows it.
fn edges(
    codebase: &CodebaseMetadata,
    from: SymbolIdentifier,
    references: &[(SymbolIdentifier, SymbolReferenceKind)],
    by_members: &HashSet<(Word, SymbolIdentifier)>,
    numbers: &HashMap<SymbolIdentifier, u32>,
) -> Vec<Edge> {
    let (from, within) = from;
    let constructed: WordSet = references
        .iter()
        .filter(|((_, member), _)| *member == word("__construct"))
        .map(|((class, _), _)| *class)
        .collect();
    let served = references.iter().any(|((class, _), _)| *class == word(TEST_SERVER));

    references
        .iter()
        .map(|(target, kind)| {
            let (class, member) = *target;
            let does = if class == empty_word() {
                Does::Nothing
            } else if member == empty_word() {
                // What a member names is followed from the member, when the test reaches it.
                let echo = within == empty_word() && by_members.contains(&(from, *target));
                if *kind == SymbolReferenceKind::Body && !echo {
                    // A class a body constructs by hand takes what the body hands it, unless the body serves it too.
                    Does::Names { by_hand: constructed.contains(&class) && !served, served }
                } else {
                    Does::Nothing
                }
            } else {
                // An enum's cases are its objects, which no `new` creates.
                let creates = (member == word("__construct") && *kind == SymbolReferenceKind::Body)
                    || codebase.class_like_row(class).is_some_and(|class| class.kind.is_enum());

                Does::Calls { creates }
            };

            Edge { target: numbers[target], does }
        })
        .collect()
}

#[derive(Clone)]
struct Walk<'graph, 'codebase> {
    graph: &'graph ReferenceGraph<'codebase>,
    services: &'graph Served<'codebase>,
    reach: Reach,
    pending: Vec<u32>,
    /// Each member a reached body calls.
    called: Bits,
    /// The methods called on each class-like, so a class created later runs its own.
    called_on: HashMap<u32, Vec<Word>>,
    /// The created class-likes below each class-like, so a method called later runs theirs.
    created_under: HashMap<u32, Vec<u32>>,
    /// Each class whose services the walk has built.
    built: Bits,
    /// Each class-like whose values made from data the walk has created.
    expanded: Bits,
}

impl Walk<'_, '_> {
    /// Everything `method`, which the runner calls on an object of the class keyed `class`, reaches beside what the walk
    /// reached already. The method may be a parent's.
    fn to(mut self, class: Word, method: Word) -> Reach {
        self.run(runs(self.graph.codebase, &self.graph.numbers, class, method));
        self.finish();

        self.reach
    }

    fn finish(&mut self) {
        while let Some(declaration) = self.pending.pop() {
            self.follow(declaration);
        }
    }

    fn visit(&mut self, declaration: u32) {
        if self.reach.declarations.insert(declaration) {
            self.pending.push(declaration);
        }
    }

    fn run(&mut self, runs: Runs) {
        match runs {
            Runs::Declaration(declaration) => self.visit(declaration),
            Runs::Unnamed { any_effect } => self.reach.any_effect |= any_effect,
        }
    }

    fn follow(&mut self, declaration: u32) {
        let graph = self.graph;
        for edge in graph.references(declaration) {
            self.visit(edge.target);
            let Some(class) = graph.declarations[edge.target as usize].class else {
                continue;
            };
            match edge.does {
                Does::Nothing => {}
                Does::Names { by_hand, served } => self.named(class, by_hand, served),
                Does::Calls { creates } => {
                    if creates {
                        self.create(class);
                    }
                    self.call(edge.target);
                }
            }
        }
    }

    /// Records that a body names `class`, which can make an object of it from data, as `Json.parse<T>` does: a
    /// program the container builds, or each variant of a tagged class and each class its properties hold.
    fn named(&mut self, class: u32, by_hand: bool, served: bool) {
        let graph = self.graph;
        let Some(facts) = graph.facts(class) else {
            return;
        };
        if facts.program {
            if by_hand {
                return;
            }
            let name = short_name(facts.original_name);
            let through = if served { format!("`TestServer<{name}>` and `{name}`") } else { format!("`{name}`") };
            self.build(class, Some(through));
            // The engine calls `main`, as for `TestServer<TFront>`, with no call written.
            if let Some(&main) = graph.numbers.get(&(graph.classes[class as usize].name, word(PROGRAM_ENTRY))) {
                self.call(main);
            }
            return;
        }
        if facts.interface {
            return;
        }
        let mut made = vec![class];
        while let Some(one) = made.pop() {
            if !self.expanded.insert(one) {
                continue;
            }
            let Some(facts) = graph.facts(one) else {
                continue;
            };
            self.create(one);
            made.extend_from_slice(&facts.holds);
        }
    }

    /// Creates `class` as the container does, with the services its main constructor takes. `entry` says how the test
    /// gets to a class it did not start from.
    fn build(&mut self, class: u32, entry: Option<String>) {
        self.create(class);
        if !self.built.insert(class) {
            return;
        }
        let graph = self.graph;
        let Some(metadata) = graph.codebase.get_class_like(graph.classes[class as usize].name) else {
            return;
        };
        let key = (self.services.module, class);
        let known = graph.dependencies.lock().unwrap_or_else(PoisonError::into_inner).get(&key).cloned();
        let dependencies = known.unwrap_or_else(|| {
            let found = Arc::new(self.services.services.dependencies(metadata));
            graph.dependencies.lock().unwrap_or_else(PoisonError::into_inner).insert(key, Arc::clone(&found));

            found
        });
        for dependency in dependencies.iter() {
            match *dependency {
                Dependency::Class(one, bound) => {
                    if let Some(&one) = graph.class_numbers.get(&graph.codebase.class_key(one)) {
                        self.takes(one, bound, entry.as_deref());
                        self.create(one);
                    }
                }
                Dependency::Expression(lambda, bound) => {
                    let Some(&declaration) = graph.numbers.get(&(empty_word(), lambda)) else {
                        continue;
                    };
                    for edge in graph.references(declaration) {
                        let made = &graph.declarations[edge.target as usize];
                        if made.name.1 == word("__construct")
                            && let Some(made) = made.class
                        {
                            self.takes(made, bound, entry.as_deref());
                        }
                    }
                    self.visit(declaration);
                }
                Dependency::Module(file) => {
                    self.reach.modules.insert(file);
                }
            }
        }
    }

    /// Records the real effect the container builds when `class` is one the test's own module doesn't bind.
    fn takes(&mut self, class: u32, bound: Bound<'_>, entry: Option<&str>) {
        if bound.by_test || !self.graph.facts(class).is_some_and(|facts| facts.real_effect) {
            return;
        }
        let effect = self.graph.classes[class as usize].name;
        let binding = real_binding(self.graph.codebase, bound.binding, effect);
        if self.reach.unbound.iter().any(|unbound| unbound.effect == effect && unbound.binding == binding) {
            return;
        }
        let through =
            entry.map(str::to_owned).or_else(|| bound.holder.map(|holder| format!("`{}`", short_name(holder))));
        self.reach.unbound.push(Unbound { effect, binding, through, module: bound.module });
    }

    /// Records that the member `declaration` is called on its class-like, and reaches what runs for it there and on
    /// each created class below it.
    fn call(&mut self, declaration: u32) {
        if !self.called.insert(declaration) {
            return;
        }
        let graph = self.graph;
        let called = &graph.declarations[declaration as usize];
        let (Some(class), Some(runs_there)) = (called.class, graph.runs(declaration)) else {
            return;
        };
        let method = called.name.1;
        self.run(runs_there);
        self.called_on.entry(class).or_default().push(method);
        for one in self.created_under.get(&class).cloned().unwrap_or_default() {
            self.run(runs(graph.codebase, &graph.numbers, graph.classes[one as usize].name, method));
        }
    }

    /// Records that an object of `class` can exist: the calls already seen on it, or on what it extends or implements,
    /// run its methods, and so does what PHP or plain PHP calls with no call written. A listener of it runs when it
    /// is emitted.
    fn create(&mut self, class: u32) {
        if !self.reach.created.insert(class) {
            return;
        }
        let graph = self.graph;
        self.visit(graph.classes[class as usize].declaration);
        let Some(facts) = graph.facts(class) else {
            return;
        };
        let name = graph.classes[class as usize].name;
        for &on_create in &facts.on_create {
            self.run(on_create);
        }
        let mut listening: Vec<usize> = Vec::new();
        for one in std::iter::once(class).chain(facts.ancestors.iter().copied()) {
            for method in self.called_on.get(&one).cloned().unwrap_or_default() {
                self.run(runs(graph.codebase, &graph.numbers, name, method));
            }
            listening.extend(graph.listening.get(&one).into_iter().flatten());
        }
        for &ancestor in &facts.ancestors {
            self.created_under.entry(ancestor).or_default().push(class);
        }
        listening.sort_unstable();
        listening.dedup();
        for place in listening {
            let Listener { class: listener, method } = graph.listeners[place];
            let event = short_name(facts.original_name);
            let listener_name = graph.classes[listener as usize].name;
            let listener_name = graph.facts(listener).map_or(listener_name, |facts| facts.original_name);
            self.build(listener, Some(format!("`{event}`'s listener `{}`", short_name(listener_name))));
            self.call(method);
        }
    }
}

/// Whether `method` of `class` can run with no reference to it: a method PHP calls by its name, or one that
/// replaces a method of built-in PHP, a plain PHP package or the standard library, whose code calls it.
fn runs_unnamed(codebase: &CodebaseMetadata, class: &ClassLikeMetadata, method: Word) -> bool {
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
        if node.is_function || codebase.class_like_row(class).is_none() {
            hashes.insert((empty_word(), node.name), node.hash);
            continue;
        }
        hashes.insert((class, empty_word()), node.signature_hash);
        for member in &node.children {
            let name = if member.is_function { codebase.method_key(class, member.name) } else { member.name };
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
