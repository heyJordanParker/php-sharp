//! The front for a package's `.php`.
//!
//! It writes a method, the methods it calls and the classes it uses in the middle form, and trusts only the types PHP
//! enforces, which are the declared ones and those of what is worked out from them. Every other value is one of any type,
//! which PHP's own check guards where a type is declared.

use std::collections::BTreeSet;
use std::rc::Rc;

use mago_allocator::LocalArena;
use mago_database::file::FileId;
use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_names::ResolvedNames;
use mago_names::resolver::NameResolver;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Access;
use mago_syntax::cst::AnonymousClass;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ArgumentList;
use mago_syntax::cst::ArrayElement;
use mago_syntax::cst::AssignmentOperator;
use mago_syntax::cst::AttributeList;
use mago_syntax::cst::Binary;
use mago_syntax::cst::BinaryOperator;
use mago_syntax::cst::Call;
use mago_syntax::cst::Class;
use mago_syntax::cst::ClassConstantAccess;
use mago_syntax::cst::ClassLikeConstantSelector;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Construct;
use mago_syntax::cst::Enum;
use mago_syntax::cst::EnumCase;
use mago_syntax::cst::EnumCaseItem;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Foreach;
use mago_syntax::cst::ForeachTarget;
use mago_syntax::cst::FunctionCall;
use mago_syntax::cst::FunctionLikeParameter;
use mago_syntax::cst::FunctionLikeParameterList;
use mago_syntax::cst::Hint;
use mago_syntax::cst::Identifier;
use mago_syntax::cst::IfBody;
use mago_syntax::cst::Instantiation;
use mago_syntax::cst::Literal;
use mago_syntax::cst::Method;
use mago_syntax::cst::MethodBody;
use mago_syntax::cst::Modifier;
use mago_syntax::cst::Node;
use mago_syntax::cst::Property;
use mago_syntax::cst::PropertyItem;
use mago_syntax::cst::Statement;
use mago_syntax::cst::StaticPropertyAccess;
use mago_syntax::cst::Try;
use mago_syntax::cst::UnaryPostfixOperator;
use mago_syntax::cst::UnaryPrefixOperator;
use mago_syntax::cst::Variable;
use mago_syntax::parser::parse_file_content;

use crate::front::Unsupported;
use crate::mir;
use crate::mir::MixedOperator;
use crate::mir::Type;

mod anonymous;
mod arguments;
mod assign;
mod attributes;
mod bind;
mod bridged;
mod callable;
mod celled;
mod classes;
mod cloning;
mod closures;
mod computed;
mod constant;
mod described;
mod expressions;
mod extended;
mod free;
mod generator;
mod guarded;
mod hooks;
mod included;
mod interpolation;
mod kept;
mod lambda;
pub(crate) mod library;
mod listed;
mod loaded;
mod loose_part;
mod magic;
mod matching;
mod missing;
mod named;
mod nested;
pub(crate) mod operators;
mod overloaded;
mod parameters;
mod reference;
mod scope;
mod script;
mod set_hook;
mod settled;
mod stub;
mod switch;
mod traits;
mod unset;
mod unsettled;

pub use attributes::Attribute;
pub use included::REST;
pub use magic::EVALUATED;
pub use script::Compiled;
pub use script::Declaring;
pub use script::Listed;
pub use script::Made;
pub use script::Script;
use script::Writes;
pub use script::lower_file;
pub use script::lower_script;
pub use script::parse_error;

/// The classes and functions of the static method `method` of the class `class` of the PHP files, each a name and its
/// source.
///
/// Each method it calls is one too. The method is the first function, at `first`, and the others follow it.
///
/// Every file is one the program loads.
///
/// # Errors
///
/// Returns the first construct that is not compiled yet.
pub fn lower(
    sources: &[(&str, &[u8])],
    class: &[u8],
    method: &[u8],
    first: usize,
) -> Result<(Vec<mir::Class>, Vec<mir::Function>), Unsupported> {
    let loaded: Vec<&str> = sources.iter().map(|(file, _)| *file).collect();

    lower_package(sources, &loaded, class, method, first)
}

/// As [`lower`], for the files of an app and its packages.
///
/// `loaded` are the app's own files and the ones a package's `autoload.files` lists. A plain PHP file outside any class
/// that is not one of them, and that no `include` names, declares nothing a call by name reaches.
///
/// # Errors
///
/// Returns the first construct that is not compiled yet.
pub fn lower_package(
    sources: &[(&str, &[u8])],
    loaded: &[&str],
    class: &[u8],
    method: &[u8],
    first: usize,
) -> Result<(Vec<mir::Class>, Vec<mir::Function>), Unsupported> {
    // An anonymous class is in the program once a `new` of it is reached, so the program is lowered again until no
    // `new` reaches a class it leaves out.
    let mut reached = HashSet::default();
    loop {
        let mut asked = Vec::new();
        let entry = Entry::Method(class, method);
        let lowered = lower_reached(sources, loaded, &entry, &Outside::default(), first, &reached, &mut asked);
        if asked.is_empty() {
            return lowered.map(|linked| (linked.classes, linked.functions));
        }
        reached.extend(asked);
    }
}

/// What the classes of a program of PHP# that extend a class of a package declare again.
///
/// Each method and property is by the lowercase full name of the package's class they extend and its own name.
#[derive(Debug, Clone, Default)]
pub struct Outside {
    pub methods: Vec<(Vec<u8>, Vec<u8>)>,
    pub properties: Vec<(Vec<u8>, Vec<u8>)>,
    /// The lowercase full names, and the names while the program runs, of the classes of the program that are declared to the package's files as empty
    /// subclasses of the class they extend, so the methods they reach are written for each, and `static` names it.
    pub stubs: Vec<(Vec<u8>, Vec<u8>)>,
    /// The lowercase full names of the program's own classes, which the files reach by their names.
    pub classes: Vec<Vec<u8>>,
    /// The lowercase names of the interfaces of the program that a call goes through, each with the lowercase names of its
    /// methods, which the plain classes that implement it write for the program's calls.
    pub interfaces: Vec<(Vec<u8>, Vec<Vec<u8>>)>,
    /// The lowercase full name of the class whose `value(line, value)` calls write the value, for `sharp/bin/spec`.
    pub records: Option<Vec<u8>>,
    /// Whether the program includes a file as it runs, which the files are then linked for as for a text.
    pub includes: bool,
}

/// The classes and functions the package gave a program of PHP#.
///
/// Each slot is one a method that classes below may declare again takes: the lowercase full name of the class that
/// declares it, its lowercase name and its place.
#[derive(Debug)]
pub struct Linked {
    pub classes: Vec<mir::Class>,
    pub functions: Vec<mir::Function>,
    pub slots: Vec<(Vec<u8>, Vec<u8>, usize)>,
    /// The lowercase full name of each class no file declares that the files make by its name, which the program's own
    /// class of that name stands for.
    pub made_by_name: Vec<Vec<u8>>,
}

/// The package's classes a program of PHP# makes, and the methods of each it calls.
///
/// Each function that is not compiled yet is written as one that throws where it runs, and the functions are written
/// from `first`.
///
/// # Errors
///
/// Returns the first construct that stops a class from being made.
pub fn lower_linked(
    sources: &[(&str, &[u8])],
    loaded: &[&str],
    calls: &[(&[u8], &[u8])],
    outside: &Outside,
    first: usize,
) -> Result<Linked, Unsupported> {
    let mut reached = HashSet::default();
    loop {
        let mut asked = Vec::new();
        let entry = Entry::Calls(calls);
        let lowered = lower_reached(sources, loaded, &entry, outside, first, &reached, &mut asked);
        if asked.is_empty() {
            return lowered;
        }
        reached.extend(asked);
    }
}

/// What the program starts from.
enum Entry<'entry> {
    /// The method of the class, as a test of the package runs it.
    Method(&'entry [u8], &'entry [u8]),
    /// The classes a program of PHP# makes, and the methods of each that it calls, which is all it asks of a class it
    /// calls none of.
    Calls(&'entry [(&'entry [u8], &'entry [u8])]),
}

fn lower_reached(
    sources: &[(&str, &[u8])],
    loaded: &[&str],
    entry: &Entry<'_>,
    outside: &Outside,
    first: usize,
    reached: &HashSet<(usize, u32)>,
    asked: &mut Vec<(usize, u32)>,
) -> Result<Linked, Unsupported> {
    let link = matches!(entry, Entry::Calls(_)).then_some(());
    let arena = LocalArena::new();
    let mut classes = Vec::new();
    let mut names = Vec::new();
    let mut newlines = Vec::new();
    let mut texts = Vec::new();
    let mut free = Vec::new();
    let mut read: Vec<(&str, &[u8])> = sources.iter().copied().chain([(BUILT_IN, THROWABLE)]).collect();
    let mut place = 0;
    let mut traced = false;
    let mut unsets = HashSet::default();
    let mut rewritten = HashSet::default();
    let mut names_arguments = false;
    let mut references = 0;
    let mut constants = constant::Declared::default();
    let mut places = Vec::new();
    let mut types = Vec::new();
    // For each file, whether it does more than declare.
    let mut runs = Vec::new();
    let mut included = Vec::new();
    while let Some((file, source)) = read.get(place).copied() {
        let program = parse_file_content(&arena, FileId::new(file.as_bytes()), source);
        if program.has_errors() {
            return Err(Unsupported { file: file.to_owned(), offset: 0, construct: "A file that does not parse" });
        }
        let written: Vec<u8> = source.iter().copied().filter(|byte| !byte.is_ascii_whitespace()).collect();
        let strict = written.windows(14).any(|window| window == b"strict_types=1");
        let resolved = NameResolver::new(&arena).resolve(program);
        let unit = Unit { place, file, strict: if strict { STRICT } else { 0 }, names: &resolved };
        find(program.statements.as_slice(), &unit, &mut classes);
        runs.push(guarded::runs_more(program.statements.as_slice()));
        loaded::included(Node::Program(program), false, &mut included);
        guarded::find_guarded(Node::Program(program), false, &unit, &mut classes, &mut places);
        guarded::find_types(Node::Program(program), false, &unit, &mut types);
        free::find_functions(program.statements.as_slice(), &unit, &mut classes, &mut free);
        anonymous::find_anonymous(Node::Program(program), &unit, &arena, &mut classes);
        // Before the classes of PHP are read, which what a class extends asks for.
        anonymous::leave_dormant(&mut classes, reached);
        names.push(resolved);
        traced = traced || arguments::reads_traces(Node::Program(program));
        unset::names(Node::Program(program), &mut unsets);
        unset::rewritten(Node::Program(program), false, &mut rewritten);
        names_arguments = names_arguments || parameters::names_some(Node::Program(program));
        references |= parameters::references(Node::Program(program));
        constant::declared(Node::Program(program), &mut constants);
        constant::literals(program.statements.as_slice(), b"", &mut constants);
        let ends = source.iter().enumerate().filter(|(_, byte)| **byte == b'\n');
        newlines.push(ends.map(|(at, _)| at).collect::<Vec<_>>());
        texts.push(source);
        place += 1;
        if place == sources.len() + 1 {
            guarded::keep_types(std::mem::take(&mut types), &mut classes);
            read.extend(extended::sources(&classes, sources).into_iter().map(|source| (BUILT_IN, source)));
        }
    }

    let never = loaded::never(sources, loaded, &classes, &included);
    let late = guarded::expand(&arena, &read, &mut classes, &places, &runs);
    let running = guarded::running(&classes, &read, &runs);
    extended::give_cases(&mut classes);
    extended::adopt(&mut classes);
    traits::adapt(&arena, &mut classes)?;
    // The classes whose methods bind a property by name, which the classes it may be declared by are found from.
    let mut bound_in: HashMap<Vec<u8>, HashSet<Vec<u8>>> = HashMap::default();
    for declared in &classes {
        let mut names = HashSet::default();
        for member in declared.members {
            reference::bound_properties(Node::ClassLikeMember(member), &mut names);
        }
        for name in names {
            bound_in.entry(name).or_default().insert(declared.full.to_vec());
        }
    }
    let says = |word: &[u8]| sources.iter().any(|(_, text)| text.windows(word.len()).any(|held| held == word));
    let mut front = Front {
        file: "",
        class: 0,
        text: 0,
        reading: Vec::new(),
        classes,
        by_name: named::Named::default(),
        names,
        newlines,
        texts,
        used: Vec::new(),
        called: Vec::new(),
        bound: 0,
        script: false,
        widened: HashSet::default(),
        ending: HashMap::default(),
        kept: HashSet::default(),
        counting: HashMap::default(),
        traced,
        enclosing: Enclosing::default(),
        unsettled: Vec::new(),
        later: Vec::new(),
        later_functions: Vec::new(),
        hook: None,
        static_starts: Vec::new(),
        static_locals: HashMap::default(),
        scoped: false,
        weighed: HashSet::default(),
        bounded: false,
        functions: Vec::new(),
        namespaces: Vec::new(),
        first,
        slots: Vec::new(),
        made: HashSet::default(),
        closures: HashMap::default(),
        named: HashSet::default(),
        runs_text: outside.includes,
        computed: false,
        clones_any: false,
        reflects: false,
        makes_bare: says(b"newInstanceWithoutConstructor"),
        mirrors: says(b"Reflection") || says(b"get_class_methods"),
        tells_docs: says(b"getDocComment"),
        described: Vec::new(),
        computed_names: false,
        asked_constants: BTreeSet::new(),
        asked_whole: computed::Asked::default(),
        evals: outside.includes,
        dumps: false,
        named_reads: std::cell::Cell::new(false),
        discarded: false,
        reference_call: false,
        unsets,
        rewritten,
        leaves_unset: std::cell::RefCell::default(),
        constants,
        bound_in,
        celled: std::cell::OnceCell::new(),
        taking_references: std::cell::OnceCell::new(),
        lets_go: std::cell::RefCell::default(),
        writes: |_| (0, 0),
        raises: false,
        unserializes: false,
        foreign: HashSet::default(),
        caught: Vec::new(),
        lambdas: Vec::new(),
        free,
        signatures: if names_arguments { library::signatures(&arena) } else { HashMap::default() },
        references,
        writing_hook: None,
        late,
        compiled_declarations: HashMap::default(),
        running,
        never,
        reached: reached.clone(),
        asked: Vec::new(),
        made_by_name: Vec::new(),
        stubs: link.is_some(),
        stubbing: None,
        outside: outside.clone(),
    };
    // The first function may be asked for by its class's last part, when one class has it.
    let find = |front: &Front<'_>, class: &[u8]| {
        let by_last = || front.classes.iter().position(|declared| declared.name.eq_ignore_ascii_case(class));
        let by_shown =
            || front.classes.iter().position(|declared| guarded::shown(declared.full).eq_ignore_ascii_case(class));
        front.class_named(class).or_else(by_shown).or_else(by_last)
    };
    match entry {
        Entry::Method(class, method) => {
            let Some(class) = find(&front, class) else {
                return Err(Unsupported { file: String::new(), offset: 0, construct: "A class that no file declares" });
            };
            front.called.push((class, method.to_vec(), class));
        }
        Entry::Calls(calls) => {
            for (class, method) in *calls {
                let Some(class) = find(&front, class) else {
                    return Err(Unsupported {
                        file: String::new(),
                        offset: 0,
                        construct: "A class that no file declares",
                    });
                };
                front.use_class(class)?;
                front.made.insert(class);
                front.function_of(class, NEW);
                let above = front.above(class);
                for (interface, methods) in &outside.interfaces {
                    if !above.iter().any(|name| name.eq_ignore_ascii_case(interface)) {
                        continue;
                    }
                    front.raises = true;
                    for name in methods {
                        if let Some((held, _)) = front.method_of(class, name) {
                            front.function_bound(held, name, class);
                        }
                    }
                }
                // A plain class's `__toString` is its `toString` in a program of PHP#.
                let method = if method.eq_ignore_ascii_case(b"toString")
                    && front.method_of(class, method).is_none()
                    && front.method_of(class, b"__toString").is_some()
                {
                    b"__toString".as_slice()
                } else {
                    method
                };
                if !method.is_empty() {
                    // The program calls it by its name, so each class below the one that declares it runs it by that name too.
                    front.named.insert(method.to_ascii_lowercase());
                    // A method the class takes from the one it extends is written for this class.
                    let held = front.method_of(class, method).map_or(class, |(held, _)| held);
                    front.function_bound(held, method, class);
                }
            }
        }
    }
    let lowered = front.program(Vec::new());
    asked.append(&mut front.asked);
    let slots = front
        .slots
        .iter()
        .enumerate()
        .map(|(place, (class, name))| {
            (front.classes[*class].full.to_ascii_lowercase(), name.to_ascii_lowercase(), place)
        })
        .collect();

    let made_by_name = std::mem::take(&mut front.made_by_name);

    lowered.map(|(classes, functions)| Linked { classes, functions, slots, made_by_name })
}

/// A class or an interface of the files.
#[derive(Clone)]
struct Declared<'program> {
    file: &'program str,
    /// `STRICT` when the file declares `strict_types`, and nothing otherwise.
    strict: u64,
    name: &'program [u8],
    /// The name with its namespace.
    full: &'program [u8],
    /// The file's place among the files.
    unit: usize,
    members: &'program [ClassLikeMember<'program>],
    /// The interfaces it implements, or that an interface extends.
    implements: Vec<&'program [u8]>,
    /// The class's node, none for an interface.
    class: Option<&'program Class<'program>>,
    /// The node of a `new class {}`.
    anonymous: Option<&'program AnonymousClass<'program>>,
    /// The enum's node, none for a class and an interface.
    enumeration: Option<&'program Enum<'program>>,
    /// The class it extends.
    parent: Option<&'program [u8]>,
    /// The traits it uses.
    traits: Vec<&'program [u8]>,
    /// Whether it is a trait, which has no node either.
    is_trait: bool,
    /// Where the whole declaration is written, and where its name is. None for one no file writes.
    written: Option<(Span, Span)>,
    /// The attributes of an interface or a trait, which has no node.
    attributes: &'program [AttributeList<'program>],
}

impl Declared<'_> {
    fn is_class(&self) -> bool {
        self.class.is_some() || self.anonymous.is_some()
    }

    /// Whether it is a class or an enum, whose objects a program may hold, as no interface's or trait's are.
    fn has_objects(&self) -> bool {
        self.is_class() || self.enumeration.is_some()
    }
}

/// A file being read for its classes.
struct Unit<'unit, 'program> {
    place: usize,
    file: &'program str,
    strict: u64,
    names: &'unit ResolvedNames<'program>,
}

/// The name an identifier written in a file is, with its namespace.
fn full_name<'program>(names: &ResolvedNames<'program>, name: &Identifier<'program>) -> &'program [u8] {
    names.resolve(name).unwrap_or_else(|| name.value())
}

fn find<'program>(
    statements: &'program [Statement<'program>],
    unit: &Unit<'_, 'program>,
    found: &mut Vec<Declared<'program>>,
) {
    for statement in statements {
        let mut enumeration = None;
        let (name, members, class, parent, implements) = match statement {
            Statement::Namespace(namespace) => {
                find(namespace.statements().as_slice(), unit, found);
                continue;
            }
            Statement::Class(node) => {
                let parent = node.extends.iter().flat_map(|list| list.types.iter()).next();
                let parent = parent.map(|name| full_name(unit.names, name));
                let implements = node.implements.iter().flat_map(|list| list.types.iter());
                let implements: Vec<_> = implements.map(|name| full_name(unit.names, name)).collect();
                (&node.name, node.members.as_slice(), Some(node), parent, implements)
            }
            Statement::Interface(node) => {
                let extends = node.extends.iter().flat_map(|list| list.types.iter());
                let extends: Vec<_> = extends.map(|name| full_name(unit.names, name)).collect();
                (&node.name, node.members.as_slice(), None, None, extends)
            }
            Statement::Enum(node) => {
                enumeration = Some(node);
                let implements = node.implements.iter().flat_map(|list| list.types.iter());
                let implements: Vec<_> = implements.map(|name| full_name(unit.names, name)).collect();
                (&node.name, node.members.as_slice(), None, None, implements)
            }
            // A trait is no type: a class that uses it takes its members.
            Statement::Trait(node) => (&node.name, node.members.as_slice(), None, None, Vec::new()),
            _ => continue,
        };
        let traits = members.iter().flat_map(|member| match member {
            ClassLikeMember::TraitUse(used) => {
                used.trait_names.iter().map(|name| full_name(unit.names, name)).collect()
            }
            _ => Vec::new(),
        });
        let traits = traits.collect();
        found.push(Declared {
            traits,
            is_trait: matches!(statement, Statement::Trait(_)),
            written: Some((statement.span(), name.span)),
            attributes: match statement {
                Statement::Interface(node) => node.attribute_lists.as_slice(),
                Statement::Trait(node) => node.attribute_lists.as_slice(),
                _ => &[],
            },
            file: unit.file,
            strict: unit.strict,
            unit: unit.place,
            full: unit.names.resolve(name).unwrap_or(name.value),
            name: name.value,
            members,
            implements,
            class,
            anonymous: None,
            enumeration,
            parent,
        });
    }
}

/// The bits of a mask of sharp/runtime's `sharp_mixed_check`.
const NULL: u64 = 1;
const BOOL: u64 = 2;
const INT: u64 = 4;
const FLOAT: u64 = 8;
const STRING: u64 = 16;
const ARRAY: u64 = 32;
const OBJECT: u64 = 64;
const STRICT: u64 = 128;
const STD_CLASS: u64 = 256;

/// The types a declared type takes, none for one that takes any.
fn mask(hint: &Hint<'_>) -> Option<u64> {
    Some(match hint {
        Hint::Parenthesized(inner) => mask(inner.hint)?,
        Hint::Nullable(inner) => NULL | mask(inner.hint)?,
        Hint::Union(union) => mask(union.left)? | mask(union.right)?,
        Hint::Null(_) => NULL,
        Hint::True(_) | Hint::False(_) | Hint::Bool(_) => BOOL,
        Hint::Integer(_) => INT,
        Hint::Float(_) => FLOAT,
        Hint::String(_) => STRING,
        Hint::Array(_) => ARRAY,
        Hint::Iterable(_) => ARRAY | OBJECT,
        Hint::Callable(_) => STRING | ARRAY | OBJECT,
        Hint::Identifier(name) if classes::is_std_class(name.value()) => STD_CLASS,
        Hint::Object(_)
        | Hint::Identifier(_)
        | Hint::Self_(_)
        | Hint::Static(_)
        | Hint::Parent(_)
        | Hint::Intersection(_) => OBJECT,
        _ => return None,
    })
}

/// A declared type as PHP's messages write it.
fn type_written(hint: &Hint<'_>) -> Vec<u8> {
    match hint {
        Hint::Parenthesized(inner) => type_written(inner.hint),
        Hint::Nullable(inner) => [b"?".as_slice(), &type_written(inner.hint)].concat(),
        Hint::Union(union) => [type_written(union.left), type_written(union.right)].join(&b'|'),
        Hint::Identifier(name) => name.value().to_vec(),
        Hint::Null(_) => b"null".to_vec(),
        Hint::True(_) => b"true".to_vec(),
        Hint::False(_) => b"false".to_vec(),
        Hint::Bool(_) => b"bool".to_vec(),
        Hint::Integer(_) => b"int".to_vec(),
        Hint::Float(_) => b"float".to_vec(),
        Hint::String(_) => b"string".to_vec(),
        Hint::Array(_) => b"array".to_vec(),
        Hint::Iterable(_) => b"iterable".to_vec(),
        Hint::Callable(_) => b"callable".to_vec(),
        Hint::Object(_) => b"object".to_vec(),
        Hint::Self_(_) => b"self".to_vec(),
        Hint::Static(_) => b"static".to_vec(),
        Hint::Parent(_) => b"parent".to_vec(),
        _ => b"mixed".to_vec(),
    }
}

/// Whether a declared type is held as a value of any type, which is checked where it is declared.
fn is_checked(hint: &Hint<'_>) -> bool {
    if let Hint::Identifier(name) = hint {
        return classes::is_std_class(name.value())
            || classes::is_runtime_type(name.value())
            || is_closure(name.value());
    }
    matches!(
        hint,
        Hint::Parenthesized(_)
            | Hint::Nullable(_)
            | Hint::Union(_)
            | Hint::Null(_)
            | Hint::True(_)
            | Hint::False(_)
            | Hint::Iterable(_)
            | Hint::Callable(_)
            | Hint::Object(_)
            | Hint::Intersection(_)
    )
}

fn is_closure(name: &[u8]) -> bool {
    name.strip_prefix(b"\\").unwrap_or(name).eq_ignore_ascii_case(b"Closure")
}

/// A value's type, and for an object the class it is, which is one of `Front::classes`.
type Kind = (Type, Option<usize>);

#[derive(Clone)]
struct Field<'program> {
    /// Without its `$`.
    name: &'program [u8],
    kind: Kind,
    default: Option<&'program Expression<'program>>,
    /// The declaration whose file writes the default.
    text: usize,
    public: bool,
    private: bool,
    /// Who may write it where that is fewer than may read it, as `sharp/runtime`'s writers number them.
    writers: u8,
    /// The class that declares it, by its full name.
    declared_by: &'program [u8],
    /// The check a write runs, for a property held as a value of any type.
    check: Option<u64>,
    /// Its type as PHP's messages write it.
    written: Vec<u8>,
    classes: Vec<u8>,
}

impl Field<'_> {
    /// Whether a new object's property holds null before anything sets it, as one with no type does.
    fn starts_null(&self) -> bool {
        self.written.is_empty()
    }
}

/// What a call by name takes for each method function of each used class.
type Signatures = HashMap<usize, Vec<(mir::FunctionId, Vec<mir::Taken>)>>;

/// A class the functions make or read, by its place in the middle form.
struct Used<'program> {
    declared: usize,
    /// What each field of the object that holds a class's static properties starts as, for that object's class.
    statics: Option<Vec<i64>>,
    /// Each static property that starts as other than such a word, and its first value.
    first_values: Vec<(usize, mir::Expression)>,
    properties: Vec<Rc<Field<'program>>>,
    /// Each method it takes from a class it extends that a call by name runs.
    inherited: Vec<(Vec<u8>, mir::FunctionId)>,
}

/// The file of what PHP itself declares.
const BUILT_IN: &str = "PHP";
const THROWABLE: &[u8] = include_bytes!("php/throwable.php");
/// The functions that give an enum case's `value` and `name`. No method has these names.
const VALUE_OF_CASE: &[u8] = b"->value";
const NAME_OF_CASE: &[u8] = b"->name";
const CONSTRUCTOR: &[u8] = b"__construct";
/// The function `new` calls, which sets each property's default before the constructor runs. No method has the name.
const NEW: &[u8] = b"new object";

/// What starts the name of the function that holds the body of a method with `yield`. The class that declares it and
/// the method's own name follow, each after a byte no PHP name has.
const YIELDS: &[u8] = b"\x03yields\x03";
/// What starts the name of the function of a method declared with `&`, which gives back the shared value it returns.
/// The method's own name follows.
const REFERENCED: &[u8] = b"\x04reference\x04";
/// The function `ReflectionClass::newInstanceWithoutConstructor` calls, which sets each property's default alone.
const BARE: &[u8] = b"bare object";

const DESTRUCTOR: &[u8] = b"__destruct";

struct Front<'program> {
    /// The file and the class of the function being written.
    file: &'program str,
    class: usize,
    /// The declaration whose text is being read, which is a trait where the class takes the member from one.
    text: usize,
    /// The constants whose values are being written, each by its class and its name.
    reading: Vec<(usize, Vec<u8>)>,
    classes: Vec<Declared<'program>>,
    /// Where each class is in `classes`, by its name.
    by_name: named::Named,
    /// The names each file's identifiers are.
    names: Vec<ResolvedNames<'program>>,
    /// Where each file's lines end.
    newlines: Vec<Vec<usize>>,
    /// The text of each file.
    texts: Vec<&'program [u8]>,
    used: Vec<Used<'program>>,
    /// The classes and methods the functions call, in the order their ids are taken.
    /// Each method written: the class that declares it, its name, and the class `static` names in it.
    called: Vec<(usize, Vec<u8>, usize)>,
    /// The class `static` names in the function being written.
    bound: usize,
    first: usize,
    /// The methods the functions call by the object's class, each with the class or interface that declares it first, in
    /// the order their slots are taken.
    slots: Vec<(usize, Vec<u8>)>,
    /// Whether the function being written is a script's, whose variables hold values of any type.
    /// The variables of the function being written that hold values of more than one type.
    widened: HashSet<Vec<u8>>,
    /// The flag a chain with `?->` in it sets when one of its `?->` found null, by the place of that `?->`.
    ending: HashMap<Span, mir::Local>,
    /// The variables of the function being written that may hold nothing where they are read.
    unsettled: Vec<Vec<u8>>,
    /// The variables of the function being written that it passes where the call keeps the reference.
    kept: HashSet<Vec<u8>>,
    script: bool,
    /// Whether a function of each name asks for its arguments, once a call of the name is written.
    counting: HashMap<Vec<u8>, bool>,
    /// Whether the program reads the arguments of the calls it is in.
    traced: bool,
    /// The method, function or closure whose body is being written, which names the closures in it.
    enclosing: Enclosing,
    /// The classes of a text that are declared as their statements run.
    later: Vec<usize>,
    later_functions: Vec<&'program mago_syntax::cst::Function<'program>>,
    /// The property whose hook is being written.
    hook: Option<Vec<u8>>,
    /// What a text writes to its static properties before it runs, for those that start as no word holds.
    static_starts: Vec<mir::Statement>,
    /// The field of a class's statics that keeps each `static` variable, by the class, the file it is written in and
    /// where the variable stands.
    static_locals: HashMap<(usize, usize, u32), (mir::ClassId, usize)>,
    /// The variables the method being written asks `is_int` or `is_float` of, whose sum, difference, product or
    /// negation may be the `float` PHP makes of an `int` past its range.
    weighed: HashSet<Vec<u8>>,
    /// Whether the statement being written steps the counter its loop's condition bounds, which stays in an `int`.
    bounded: bool,
    /// Whether the method being written runs text, so each of its variables holds a value of any type.
    scoped: bool,
    /// The functions a script declares, which its class of no name holds.
    functions: Vec<&'program mago_syntax::cst::Function<'program>>,
    /// The namespaces of the file a script is.
    namespaces: Vec<magic::Namespace>,
    /// The classes some function makes an object of.
    made: HashSet<usize>,
    /// The function of each closure a call writes, until it takes its place among the functions.
    closures: HashMap<usize, mir::Function>,
    /// Each method a call by name names, in lower case, which a used class that declares it has to hold.
    named: HashSet<Vec<u8>>,
    /// Whether the program runs text, which calls any method by name.
    runs_text: bool,
    /// Whether a call's method is named while the program runs, so it may be any method of an object.
    computed: bool,
    /// Whether the program copies an object of no known class.
    clones_any: bool,
    /// Whether the program describes classes by name, so every class it declares can be named and made.
    reflects: bool,
    /// Whether the program makes objects no constructor runs on, whose typed properties hold nothing until a write.
    makes_bare: bool,
    /// Whether the program names a class of PHP's reflection, so it keeps what its files say of each declaration.
    mirrors: bool,
    /// Whether it also keeps their doc comments.
    tells_docs: bool,
    /// What reflection tells of each closure written so far, by the class of its object.
    described: Vec<(Vec<u8>, Vec<u8>)>,
    /// Whether a property is named by a value that is worked out while the program runs.
    computed_names: bool,
    /// Each constant a program reads of a class a value names.
    asked_constants: BTreeSet<Vec<u8>>,
    /// The classes a program reads a constant of whose name it computes.
    asked_whole: computed::Asked,
    /// Whether the program runs text, which reads properties by their names.
    evals: bool,
    /// Whether the program gives an object's properties by their names, as `serialize` and `(array)` do.
    dumps: bool,
    /// Whether a property is read by its name, as of an object whose class is not known, which throws for one nothing
    /// has written.
    named_reads: std::cell::Cell<bool>,
    /// Whether the call being written has its result dropped, as a statement of that call alone does.
    discarded: bool,
    /// Whether the call being written is the right side of `= &call()`, which takes the shared value the call
    /// returns, when the method returns a reference.
    reference_call: bool,
    /// The names of the properties an `unset` somewhere in the program removes.
    unsets: HashSet<Vec<u8>>,
    /// The properties a method other than a constructor writes, by name. A `readonly` one may be written by then.
    rewritten: HashSet<Vec<u8>>,
    /// Whether each property asked about may hold nothing, by where its class's name and its own are.
    leaves_unset: std::cell::RefCell<HashMap<(usize, usize), bool>>,
    /// The constants the files declare.
    constants: constant::Declared,
    /// The names of the properties some `$object->name = &$value` binds, which hold a shared value.
    bound_in: HashMap<Vec<u8>, HashSet<Vec<u8>>>,
    /// For each name, the classes that declare a property of it that holds a shared value: those some method of a class
    /// they are in binds by name.
    celled: std::cell::OnceCell<HashMap<Vec<u8>, HashSet<Vec<u8>>>>,
    /// The class and the place there of each method that takes a parameter by reference, by its name in lower case.
    taking_references: std::cell::OnceCell<HashMap<Vec<u8>, Vec<(usize, usize)>>>,
    /// Each parameter by reference whose function is known to keep no reference to it, by where its list stands.
    lets_go: std::cell::RefCell<HashSet<(usize, usize)>>,
    /// Which arguments PHP's functions write, which a text asks the program it runs in.
    writes: Writes,
    /// Whether the runtime throws one of PHP's exceptions, which it finds by its class's name.
    raises: bool,
    /// Whether the program calls `unserialize`, which makes and fills an object of any class it declares.
    unserializes: bool,
    /// The classes of PHP's own that a text takes from the program that runs it.
    foreign: HashSet<usize>,
    /// The property whose hook is being written.
    writing_hook: Option<&'program [u8]>,
    /// The classes each `catch` of a script names, which its types count.
    caught: Vec<Vec<u8>>,
    /// The closures a script writes.
    lambdas: Vec<lambda::Lambda>,
    /// The functions the files declare outside a class.
    free: Vec<free::Free<'program>>,
    /// The parameters of each function of PHP's, where a call of the files names an argument.
    signatures: library::Signatures<'program>,
    /// The places at which some function of the files takes its argument by reference, a bit for each, where a call of a
    /// value may pass a reference.
    references: u64,
    /// The names, in lower case, that stand for a class only once a statement ran.
    late: HashSet<Vec<u8>>,
    /// The hash of each declaration of a text that the program compiled, by the place of its left brace.
    compiled_declarations: HashMap<u32, u64>,
    /// What ends the compiled name of each class whose file its first use runs.
    running: HashMap<usize, Vec<u8>>,
    /// The places of the files the program never loads.
    never: HashSet<usize>,
    /// The anonymous classes the program holds, each by its file and where its body starts.
    reached: HashSet<(usize, u32)>,
    /// The anonymous classes a `new` asked for that the program does not hold.
    asked: Vec<(usize, u32)>,
    /// The classes no file declares that a `new` names, by their lowercase full names.
    made_by_name: Vec<Vec<u8>>,
    /// Whether a method that is not compiled yet is written as one that throws where it runs, which a program of PHP#
    /// that calls the package by name needs, since no call may stop the build of the others.
    stubs: bool,
    /// The name of the function being written with a throw in the place of each part that is not compiled yet.
    stubbing: Option<Vec<u8>>,
    /// What the classes of the program of PHP# that extend a class here declare again.
    outside: Outside,
}

/// The locals of the function being written.
/// What a closure's name in a trace says of the code that writes it.
#[derive(Default, Clone)]
struct Enclosing {
    /// The class the code is in, or nothing outside a class.
    class: Vec<u8>,
    /// Whether that code has an object, which a closure in it takes.
    bound: bool,
    /// The method or function as `name()`, or the closure as its own name.
    written: Vec<u8>,
    /// The variables that hold a closure written in the code, each with which of its parameters take a reference.
    closures: HashMap<Vec<u8>, Vec<bool>>,
    /// Whether the closure written next is the value of one of those variables.
    named: bool,
    /// Whether the variable read next is the closure a call runs.
    calling: bool,
    /// Whether the variable read next is one PHP reads with no warning where it is not set.
    quiet: bool,
}

#[derive(Default, Clone)]
struct Body {
    /// The locals of a text's function that are read where they may not be set, which start unset.
    starts_unset: Vec<mir::Local>,
    /// The parameters of a function that keeps them for a trace, and their names.
    framed: Option<(Vec<mir::Local>, Vec<Vec<u8>>, bool)>,
    /// What a function that asks for its arguments holds of them.
    arguments: Option<arguments::Given>,
    locals: Vec<Type>,
    /// The class of each local that holds an object.
    classes: Vec<Option<usize>>,
    names: HashMap<Vec<u8>, mir::Local>,
    /// The variables every path to here has set. PHP reads one that is not set as null, which is not compiled.
    set: HashSet<Vec<u8>>,
    /// By each label written, what every path to it had set.
    labels: HashMap<Vec<u8>, HashSet<Vec<u8>>>,
    /// By each label not yet written, what every `goto` to it had set.
    jumped: HashMap<Vec<u8>, HashSet<Vec<u8>>>,
    /// The variables a `global` of a method's body names, which may be unset as a script's own.
    globals: HashSet<Vec<u8>>,
    returns: Option<Kind>,
    /// The check the function's result runs, when it is held as a value of any type.
    checked: Option<u64>,
    /// What a `TypeError` says of the value the body returns.
    told: Vec<u8>,
    /// The classes a script's returned object may be of.
    returned: Vec<u8>,
    /// The properties a constructor has not set yet, which PHP throws for reading.
    unset: HashSet<usize>,
    /// Whether the function gives back the shared value of what it returns, as a method declared with `&` does for
    /// `= &call()`.
    by_reference: bool,
    /// Whether this is the body of a compiled method with `yield`.
    suspends: bool,
    /// The variables that code reads by name and that the method never names itself.
    named_variables: Option<mir::Local>,
    /// Where a method that runs text holds its variables for it.
    scope: Option<scope::Scope>,
    /// The expressions already in a local, by where they stand, which run once however often they are read.
    held: HashMap<Span, (mir::Local, Type)>,
    /// The local that holds the shared value of each variable held by reference.
    shared: HashMap<Vec<u8>, mir::Local>,
    /// The field of a closure's own object that keeps each of its `static` variables, by where the variable stands.
    kept: HashMap<u32, (mir::ClassId, usize)>,
    /// The writes of variables passed by reference, which follow the call that takes them.
    back: Vec<mir::Statement>,
    /// The name of the script's function or method, which keys its `static` variables. A closure has none.
    named: Vec<u8>,
}

impl Body {
    /// Where the function holds `$this`, which a closure takes as it takes any variable.
    fn this(&self) -> mir::Local {
        self.names.get(b"$this".as_slice()).copied().unwrap_or(mir::Local(0))
    }

    fn temporary(&mut self, kind: Kind) -> mir::Local {
        self.locals.push(kind.0);
        self.classes.push(kind.1);

        mir::Local(self.locals.len() - 1)
    }
}

type Value = (mir::Expression, Type);

/// Whether the code names `$this`, or `parent`, which calls on it.
fn reads_this(node: Node<'_, '_>) -> bool {
    let mut reads = match node {
        Node::DirectVariable(variable) => variable.name == b"$this",
        Node::StaticMethodCall(_) => true,
        _ => false,
    };
    node.visit_children(&mut |child| reads |= reads_this(child));

    reads
}

/// Whether the method declares that it returns `static`.
fn returns_static(method: &Method<'_>) -> bool {
    matches!(method.return_type_hint.as_ref().map(|hint| &hint.hint), Some(Hint::Static(_)))
}

/// Whether the code says `static`, or asks which class it was called on. Where `callables` counts, so does a question
/// of what it can call, which `static::` in a name decides.
fn names_static(node: Node<'_, '_>, callables: bool) -> bool {
    let mut names = match node {
        Node::Expression(Expression::Static(_)) => true,
        Node::FunctionCall(call) => matches!(
            call.function,
            Expression::Identifier(name)
                if name.value().ends_with(b"get_called_class")
                    || (callables && name.value().ends_with(b"is_callable"))
        ),
        _ => false,
    };
    node.visit_children(&mut |child| names = names || names_static(child, callables));

    names
}

/// How a call passes on the class `static` names.
enum Passed {
    Own,
    Parent,
    This,
}

/// Each method the code calls by `self::`, `parent::` or on `$this`.
fn passed_on<'arena>(node: Node<'_, 'arena>, found: &mut Vec<(Passed, &'arena [u8])>) {
    match node {
        Node::StaticMethodCall(call) => {
            let by = match call.class {
                Expression::Self_(_) => Some(Passed::Own),
                Expression::Parent(_) => Some(Passed::Parent),
                _ => None,
            };
            if let Some(by) = by
                && let ClassLikeMemberSelector::Identifier(name) = &call.method
            {
                found.push((by, name.value));
            }
        }
        Node::MethodCall(call) => {
            if matches!(call.object, Expression::Variable(Variable::Direct(variable)) if variable.name == b"$this")
                && let ClassLikeMemberSelector::Identifier(name) = &call.method
            {
                found.push((Passed::This, name.value));
            }
        }
        _ => {}
    }
    node.visit_children(&mut |child| passed_on(child, found));
}

/// Whether other code may get hold of `$this`: it is used as anything but the object of a property's name.
fn hands_out_this(node: Node<'_, '_>) -> bool {
    let mut hands_out = match node {
        Node::PropertyAccess(access)
            if matches!(access.property, ClassLikeMemberSelector::Identifier(_))
                && matches!(access.object, Expression::Variable(Variable::Direct(variable)) if variable.name == b"$this") =>
        {
            return false;
        }
        Node::DirectVariable(variable) => variable.name == b"$this",
        Node::StaticMethodCall(_) => true,
        _ => false,
    };
    node.visit_children(&mut |child| hands_out |= hands_out_this(child));

    hands_out
}

impl Body {
    /// Takes what is set here to the label a `goto` names, and says whether it holds what the label's code reads as set.
    fn goes_to(&mut self, label: &[u8]) -> bool {
        if let Some(there) = self.labels.get(label) {
            return there.is_subset(&self.set);
        }
        let set = &self.set;
        self.jumped
            .entry(label.to_vec())
            .and_modify(|held| held.retain(|name| set.contains(name)))
            .or_insert_with(|| set.clone());

        true
    }

    /// At a label, what is set is what every way to it set.
    fn reaches(&mut self, label: &[u8]) {
        if let Some(from) = self.jumped.remove(label) {
            self.set.retain(|name| from.contains(name));
        }
        self.labels.insert(label.to_vec(), self.set.clone());
    }
}

/// Whether no path runs past the statements.
fn ends(statements: &[mir::Statement]) -> bool {
    match statements.last() {
        Some(mir::Statement::Return(_) | mir::Statement::Throw(_)) => true,
        Some(mir::Statement::If { then, otherwise, .. }) => ends(then) && ends(otherwise),
        Some(mir::Statement::Try { body, catches, finally }) => {
            ends(finally) || (ends(body) && catches.iter().all(|catch| ends(&catch.body)))
        }
        _ => false,
    }
}

/// Visits what stands in the node and may hold code: an entry of an array that is a literal, under a literal key or none,
/// holds none, and a data file has tens of thousands of them.
fn visit_code<'ast, 'arena>(node: Node<'ast, 'arena>, visit: &mut impl FnMut(Node<'ast, 'arena>)) {
    node.visit_children(&mut |child| {
        let literal = |expression: &Expression<'_>| matches!(expression, Expression::Literal(_));
        let constant = match child {
            Node::ArrayElement(ArrayElement::Value(entry)) => literal(entry.value),
            Node::ArrayElement(ArrayElement::KeyValue(entry)) => literal(entry.key) && literal(entry.value),
            _ => false,
        };
        if !constant {
            visit(child);
        }
    });
}

/// What a `TypeError` says of the value a function returns, with a zero byte where the given type goes.
fn told_return(of: &[u8], hint: &Hint<'_>) -> Vec<u8> {
    [of, b"(): Return value must be of type ", &type_written(hint), b", \0 returned"].concat()
}

/// What a `TypeError` says of the argument at the position, with a zero byte where the given type goes.
fn told_argument(of: &[u8], parameter: &FunctionLikeParameter<'_>, position: usize) -> Vec<u8> {
    let number = (position + 1).to_string();
    let written = parameter.hint.as_ref().map_or_else(Vec::new, type_written);
    // PHP names no argument that a variadic parameter gathers.
    let name = match parameter.ellipsis {
        Some(_) => Vec::new(),
        None => [b" (", parameter.variable.name, b")"].concat(),
    };

    [of, b"(): Argument #", number.as_bytes(), &name, b" must be of type ", &written, b", \0 given"].concat()
}

/// What a `TypeError` says of a check PHP gives no message of its own here.
const UNTOLD: &[u8] = b"A value of type \0 where another type is taken";

/// A value of the type as one of any type.
/// `call`, once `told` has said what it is given.
fn after(told: Option<mir::Expression>, call: mir::Expression) -> mir::Expression {
    match told {
        Some(told) => mir::Expression::Then(Box::new(told), Box::new(call)),
        None => call,
    }
}

fn boxed(kind: Type, value: mir::Expression) -> mir::Expression {
    if kind == Type::Mixed { value } else { mir::Expression::Boxed(kind, Box::new(value)) }
}

/// The bits of `sharp_is_type` for PHP's `is_*` function of the name.
fn type_test(name: &[u8]) -> Option<i64> {
    Some(match name {
        b"is_null" => 1,
        b"is_bool" => 2,
        b"is_int" | b"is_integer" | b"is_long" => 4,
        b"is_float" | b"is_double" => 8,
        b"is_string" => 16,
        b"is_array" => 32,
        b"is_object" => 64,
        b"is_scalar" => 2 | 4 | 8 | 16,
        _ => return None,
    })
}

/// The function of sharp/runtime that PHP's function of the name is, when called with `count` arguments.
fn builtin(name: &[u8], count: usize) -> Option<(&'static str, &'static [Type], Type)> {
    use Type::Array;
    use Type::Bool;
    use Type::Float;
    use Type::Int;
    use Type::Mixed;
    use Type::Text;

    let found: (&'static str, &'static [Type], Type) = match (name, count) {
        (b"is_numeric", 1) => ("sharp_php_is_numeric", &[Mixed], Bool),
        (b"strtolower", 1) => ("sharp_php_strtolower", &[Text], Text),
        (b"strtoupper", 1) => ("sharp_php_strtoupper", &[Text], Text),
        (b"ucfirst", 1) => ("sharp_php_ucfirst", &[Text], Text),
        (b"lcfirst", 1) => ("sharp_php_lcfirst", &[Text], Text),
        (b"stripcslashes", 1) => ("sharp_php_stripcslashes", &[Text], Text),
        (b"ip2long", 1) => ("sharp_php_ip2long", &[Text], Mixed),
        (b"inet_ntop", 1) => ("sharp_php_inet_ntop", &[Text], Mixed),
        (b"trim", 1) => ("sharp_trim", &[Text], Text),
        (b"ltrim", 1) => ("sharp_ltrim", &[Text], Text),
        (b"rtrim", 1) => ("sharp_php_rtrim", &[Text], Text),
        (b"trim", 2) => ("sharp_trim_of", &[Text, Text], Text),
        (b"ltrim", 2) => ("sharp_ltrim_of", &[Text, Text], Text),
        (b"rtrim", 2) => ("sharp_rtrim_of", &[Text, Text], Text),
        (b"str_contains", 2) => ("sharp_php_str_contains", &[Text, Text], Bool),
        (b"str_starts_with", 2) => ("sharp_php_str_starts_with", &[Text, Text], Bool),
        (b"str_ends_with", 2) => ("sharp_php_str_ends_with", &[Text, Text], Bool),
        (b"str_repeat", 2) => ("sharp_php_str_repeat", &[Text, Int], Text),
        (b"substr", 2) => ("sharp_php_substr", &[Text, Int], Text),
        (b"substr", 3) => ("sharp_substr_of", &[Text, Int, Int], Text),
        (b"strpos", 2) => ("sharp_strpos", &[Text, Text], Mixed),
        (b"strrpos", 2) => ("sharp_strrpos", &[Text, Text], Mixed),
        (b"str_replace", 3) => ("sharp_php_str_replace", &[Mixed, Mixed, Text], Text),
        (b"implode" | b"join", 2) => ("sharp_php_implode", &[Text, Array], Text),
        (b"explode", 2) => ("sharp_php_explode", &[Text, Text], Array),
        (b"in_array", 2) => ("sharp_in_array", &[Mixed, Array], Bool),
        (b"in_array", 3) => ("sharp_in_array", &[Mixed, Array, Bool], Bool),
        (b"array_key_exists", 2) => ("sharp_array_key_exists", &[Mixed, Array], Bool),
        (b"array_keys", 1) => ("sharp_array_keys", &[Array], Array),
        (b"array_values", 1) => ("sharp_array_values", &[Array], Array),
        (b"array_flip", 1) => ("sharp_array_flip", &[Array], Array),
        (b"array_reverse", 1) => ("sharp_array_reverse", &[Array], Array),
        (b"array_slice", 2) => ("sharp_array_slice", &[Array, Int], Array),
        (b"array_slice", 3) => ("sharp_array_slice_of", &[Array, Int, Int], Array),
        (b"preg_match", 2) => ("sharp_php_preg_match", &[Text, Text], Mixed),
        (b"preg_split", 2) => ("sharp_php_preg_split", &[Text, Text], Mixed),
        (b"preg_replace", 3) => ("sharp_preg_replace", &[Text, Text, Text], Mixed),
        (b"explode", 3) => ("sharp_explode_of", &[Text, Text, Int], Array),
        (b"strpos", 3) => ("sharp_strpos_from", &[Text, Text, Int], Mixed),
        (b"strtr", 3) => ("sharp_php_strtr", &[Text, Text, Text], Text),
        (b"dirname", 1) => ("sharp_dirname", &[Text], Text),
        (b"dirname", 2) => ("sharp_dirname_of", &[Text, Int], Text),
        (b"basename", 1) => ("sharp_basename", &[Text], Text),
        (b"basename", 2) => ("sharp_basename_of", &[Text, Text], Text),
        (b"is_file", 1) => ("sharp_is_file", &[Text], Bool),
        (b"getcwd", 0) => ("sharp_getcwd", &[], Mixed),
        (b"floor", 1) => ("sharp_floor", &[Float], Float),
        (b"is_finite", 1) => ("sharp_is_finite", &[Float], Bool),
        (b"is_infinite", 1) => ("sharp_is_infinite", &[Float], Bool),
        (b"array_sum", 1) => ("sharp_array_sum", &[Array], Mixed),
        (b"array_key_first", 1) => ("sharp_array_key_first", &[Array], Mixed),
        (b"array_is_list", 1) => ("sharp_array_is_list", &[Array], Bool),
        (b"spl_object_id", 1) => ("sharp_spl_object_id", &[Mixed], Int),
        (b"gc_collect_cycles", 0) => ("sharp_gc_collect_cycles", &[], Int),
        (b"array_unique", 1) => ("sharp_array_unique", &[Array], Array),
        (b"array_combine", 2) => ("sharp_array_combine", &[Array, Array], Array),
        (b"array_fill", 3) => ("sharp_array_fill", &[Int, Int, Mixed], Array),
        (b"gettype", 1) => ("sharp_gettype", &[Mixed], Text),
        (b"md5", 1) => ("sharp_md5", &[Text], Text),
        (b"version_compare", 2) => ("sharp_version_compare", &[Text, Text], Int),
        (b"mb_strlen", 1) => ("sharp_php_mb_strlen", &[Text], Int),
        (b"mb_strtolower", 1) => ("sharp_php_mb_strtolower", &[Text], Text),
        (b"mt_rand", 0) => ("sharp_mt_rand", &[], Int),
        (b"mt_rand", 2) => ("sharp_mt_rand_between", &[Int, Int], Int),
        (b"serialize", 1) => ("sharp_serialize", &[Mixed], Text),
        (b"var_export", 2) => ("sharp_var_export", &[Mixed, Bool], Mixed),
        (b"ob_start", 0) => ("sharp_ob_start", &[], Bool),
        (b"ob_get_level", 0) => ("sharp_ob_get_level", &[], Int),
        (b"ob_get_contents", 0) => ("sharp_ob_get_contents", &[], Mixed),
        (b"ob_get_clean", 0) => ("sharp_ob_get_clean", &[], Mixed),
        (b"ob_end_clean", 0) => ("sharp_ob_end_clean", &[], Bool),
        (b"ob_end_flush", 0) => ("sharp_ob_end_flush", &[], Bool),
        (b"ini_get", 1) => ("sharp_ini_get", &[Text], Mixed),
        (b"ini_set", 2) => ("sharp_ini_set", &[Text, Text], Mixed),
        (b"error_reporting", 0) => ("sharp_error_reporting", &[], Int),
        (b"error_reporting", 1) => ("sharp_error_reporting_set", &[Int], Int),
        (b"extension_loaded", 1) => ("sharp_extension_loaded", &[Text], Bool),
        (b"memory_get_usage", 0) => ("sharp_memory_get_usage", &[], Int),
        (b"memory_get_peak_usage", 0) => ("sharp_memory_get_peak_usage", &[], Int),
        (b"memory_reset_peak_usage", 0) => ("sharp_memory_reset_peak_usage", &[], Bool),
        _ => return None,
    };

    Some(found)
}

/// The function that answers PHP's `ctype_` function of the name for a `string`.
fn of_a_string(name: &[u8]) -> Option<&'static str> {
    Some(match name {
        b"ctype_alnum" => "sharp_php_ctype_alnum",
        b"ctype_alpha" => "sharp_php_ctype_alpha",
        b"ctype_cntrl" => "sharp_php_ctype_cntrl",
        b"ctype_digit" => "sharp_php_ctype_digit",
        b"ctype_lower" => "sharp_php_ctype_lower",
        b"ctype_graph" => "sharp_php_ctype_graph",
        b"ctype_print" => "sharp_php_ctype_print",
        b"ctype_punct" => "sharp_php_ctype_punct",
        b"ctype_space" => "sharp_php_ctype_space",
        b"ctype_upper" => "sharp_php_ctype_upper",
        b"ctype_xdigit" => "sharp_php_ctype_xdigit",
        _ => return None,
    })
}

/// The value of a call that gives none, which is null once it has run.
fn nothing(call: mir::Expression) -> mir::Expression {
    let ran = vec![mir::Statement::Evaluate(call)];

    mir::Expression::Around(ran, Box::new(mir::Expression::Null(mir::Type::Mixed)), Vec::new())
}

/// Whether PHP's function of the name writes a variable it is given, and is not answered yet.
fn writes_argument(name: &[u8]) -> bool {
    let written: &[&[u8]] = &[b"array_multisort", b"compact", b"each", b"extract"];

    written.contains(&name)
}

/// A variable of a text's script, which is null where it is not set, with no warning.
fn defined(local: mir::Local) -> mir::Expression {
    mir::Expression::Runtime("sharp_defined", mir::Type::Mixed, vec![mir::Expression::Local(local)])
}

fn echoed(text: mir::Expression) -> mir::Statement {
    mir::Statement::Evaluate(mir::Expression::Given("sharp_echo", Type::Bool, vec![text]))
}

/// Whether the written type names a class that only the class the code is in tells.
fn names_no_class(written: &[u8]) -> bool {
    written.contains(&b'&')
        || written
            .split(|byte| *byte == b'|')
            .any(|one| matches!(one.strip_prefix(b"?").unwrap_or(one), b"self" | b"static" | b"parent"))
}

/// Whether the statements within it may be left before they run, or as they run.
fn may_not_run(statement: &Statement<'_>) -> bool {
    matches!(
        statement,
        Statement::While(_)
            | Statement::DoWhile(_)
            | Statement::For(_)
            | Statement::Foreach(_)
            | Statement::Switch(_)
            | Statement::Try(_)
    )
}

/// Takes each property of `$this` the statements write out of those still unset.
fn settle(body: &mut Body, written: &[mir::Statement]) {
    for statement in written {
        if let mir::Statement::Evaluate(mir::Expression::SetField(object, _, index, _)) = statement
            && matches!(**object, mir::Expression::Local(mir::Local(0)))
        {
            body.unset.remove(index);
        }
    }
}

/// The variables the node asks `is_int` or `is_float` of.
fn weighed_variables(node: Node<'_, '_>, weighed: &mut HashSet<Vec<u8>>) {
    if let Node::FunctionCall(call) = node
        && let Expression::Identifier(name) = call.function
        && let name = name.value().strip_prefix(b"\\").unwrap_or(name.value())
        && (name.eq_ignore_ascii_case(b"is_int") || name.eq_ignore_ascii_case(b"is_float"))
        && let Some(Argument::Positional(one)) = call.argument_list.arguments.first()
        && let Expression::Variable(Variable::Direct(variable)) = one.value
    {
        weighed.insert(variable.name.to_vec());
    }
    visit_code(node, &mut |child| weighed_variables(child, weighed));
}

/// Whether two written numbers give a sum, difference or product in the range of an `int`.
fn never_past(operator: mir::Binary, lhs: &mir::Expression, rhs: &mir::Expression) -> bool {
    let (&mir::Expression::Int(one), &mir::Expression::Int(two)) = (lhs, rhs) else {
        return false;
    };

    match operator {
        mir::Binary::Add => one.checked_add(two).is_some(),
        mir::Binary::Subtract => one.checked_sub(two).is_some(),
        mir::Binary::Multiply => one.checked_mul(two).is_some(),
        _ => false,
    }
}

/// Whether a loop's step adds 1 to the variable its condition holds below another value, or takes 1 from one it holds
/// above, which leaves it in the range of an `int`.
fn bounds(condition: &Expression<'_>, step: &Expression<'_>) -> bool {
    let (counter, up) = match step {
        Expression::UnaryPostfix(unary) => {
            (unary.operand, matches!(unary.operator, UnaryPostfixOperator::PostIncrement(_)))
        }
        Expression::UnaryPrefix(unary) => match unary.operator {
            UnaryPrefixOperator::PreIncrement(_) => (unary.operand, true),
            UnaryPrefixOperator::PreDecrement(_) => (unary.operand, false),
            _ => return false,
        },
        _ => return false,
    };
    let (Expression::Variable(Variable::Direct(counter)), Expression::Binary(binary)) = (counter, condition) else {
        return false;
    };
    let Expression::Variable(Variable::Direct(held)) = binary.lhs else {
        return false;
    };
    let strict = match binary.operator {
        BinaryOperator::LessThan(_) => up,
        BinaryOperator::GreaterThan(_) => !up,
        _ => false,
    };

    strict && held.name == counter.name
}

/// The sides and the runtime's operator of a `+`, `-`, `*` or negation, each of which may pass the range of an `int`.
/// A negation has one side, which the operator multiplies by -1.
fn past_range<'tree>(
    expression: &'tree Expression<'tree>,
) -> Option<(&'tree Expression<'tree>, Option<&'tree Expression<'tree>>, MixedOperator)> {
    let binary = match expression {
        Expression::UnaryPrefix(prefix) if matches!(prefix.operator, UnaryPrefixOperator::Negation(_)) => {
            return Some((prefix.operand, None, MixedOperator::Multiply));
        }
        Expression::Binary(binary) => binary,
        _ => return None,
    };
    let operator = match binary.operator {
        BinaryOperator::Addition(_) => MixedOperator::Add,
        BinaryOperator::Subtraction(_) => MixedOperator::Subtract,
        BinaryOperator::Multiplication(_) => MixedOperator::Multiply,
        _ => return None,
    };

    Some((binary.lhs, Some(binary.rhs), operator))
}

/// Whether the value is a literal `int` other than 0.
fn never_zero(value: &mir::Expression) -> bool {
    matches!(value, mir::Expression::Int(held) if *held != 0)
}

fn is_this(expression: &Expression<'_>) -> bool {
    matches!(expression, Expression::Variable(Variable::Direct(variable)) if variable.name == b"$this")
}

/// The visibility a declaration's modifiers give it, where not every code may reach it.
fn visibility_of(modifiers: &[Modifier<'_>]) -> Option<u8> {
    modifiers.iter().find_map(|modifier| match modifier {
        Modifier::Private(_) => Some(2),
        Modifier::Protected(_) => Some(1),
        _ => None,
    })
}

/// The method's name, of the name a function of it goes by.
fn body_of(name: &[u8]) -> &[u8] {
    if let Some(method) = name.strip_prefix(REFERENCED) {
        return method;
    }
    if name.starts_with(YIELDS) { name.rsplit(|byte| *byte == 3).next().unwrap_or(name) } else { name }
}

impl<'program> Front<'program> {
    /// The classes and the functions the functions written so far call, after them.
    fn program(
        &mut self,
        mut functions: Vec<mir::Function>,
    ) -> Result<(Vec<mir::Class>, Vec<mir::Function>), Unsupported> {
        let (tables, mut signatures) = loop {
            while let Some((class, name, bound)) = self.called.get(functions.len()).cloned() {
                // A closure's function was written where the call that takes it was.
                let written = self.closures.remove(&functions.len());
                let function = match written {
                    Some(function) => function,
                    None => {
                        self.bound = bound;
                        let before = (self.called.len(), self.lambdas.len());
                        let mut function = match self.retyped(class, &name) {
                            Err(unsupported) if self.stubs => {
                                // What the refused body reached is no part of the program.
                                self.take_back(before.0, before.1);
                                match self.stubbed(class, &name) {
                                    Some(function) => function,
                                    None => {
                                        self.take_back(before.0, before.1);
                                        self.refused_function(class, &name, unsupported)?
                                    }
                                }
                            }
                            written => written?,
                        };
                        if bound != class {
                            function.name = self.bound_name(class, &name, bound);
                            // Its code is still that of the class that declares it, which decides what it may call.
                            if let Some(method) = self.find_method(class, &name) {
                                let shown = [self.classes[class].full, b"::", method.name.value].concat();
                                function.body.insert(0, mir::Statement::Shown(shown));
                            }
                        }

                        function
                    }
                };
                functions.push(function);
            }
            // Each class that has objects fills the slots of the interfaces it implements, which may use more of both.
            let tables = self.fill_tables()?;
            self.reach_by_name()?;
            let signatures = self.signatures()?;
            if functions.len() == self.called.len() && tables.len() == self.used.len() {
                break (tables, signatures);
            }
        };
        let told = if self.script || !(self.reflects && self.mirrors) { Vec::new() } else { self.described() };
        let mut classes: Vec<mir::Class> = self
            .used
            .iter()
            .zip(tables)
            .map(|(used, methods)| {
                let fields: Vec<Type> = used.properties.iter().map(|property| self.storage(property)).collect();
                let mut name = self.classes[used.declared].full.to_vec();
                if let Some(starts) = &used.statics {
                    name.extend_from_slice(b"::");
                    let cases = vec![starts.iter().copied().map(mir::CaseValue::Int).collect()];
                    let properties = Vec::new();
                    let (exception, cyclic, inherited) = (None, false, Vec::new());
                    let (parent, above, restricted) = (Vec::new(), Vec::new(), Vec::new());
                    return mir::Class {
                        keyed: None,
                        json: None,
                        writes: None,
                        value: None,
                        name,
                        fields,
                        late: Vec::new(),
                        methods,
                        cases,
                        exception,
                        cyclic,
                        shared: false,
                        destructs: false,
                        numbered: false,
                        properties,
                        inherited,
                        parent,
                        above,
                        interface: false,
                        case_of: None,
                        restricted,
                        signatures: Vec::new(),
                        uses: Vec::new(),
                        described: Vec::new(),
                    };
                }
                // A property that holds an object, or an array of any, may reach the object that has it.
                let cyclic = fields.iter().copied().any(Type::may_hold_objects);
                // An exception object has a header for its message, whichever of `Sharp`'s types this says it is.
                let exception = self.thrown_class(used.declared).then_some(mir::Exception::InvalidOperation);

                let cases = vec![Vec::new(); self.cases_of(used.declared).len()];

                let properties = used.properties.iter().map(|property| {
                    let visibility = match (property.public, property.private) {
                        (true, _) => 0,
                        (_, false) => 1,
                        (_, true) => 2,
                    };
                    let written = if self.may_be_unset(property) { property.written.clone() } else { Vec::new() };
                    let (name, declared_by) = (property.name.to_vec(), property.declared_by.to_vec());

                    let takes = match (self.storage(property), property.kind.1) {
                        (Type::Object, Some(class)) => self.classes[class].full.to_vec(),
                        _ => Vec::new(),
                    };
                    // A typed property with no default holds nothing until something writes it.
                    let state = match (property.written.is_empty() || property.default.is_some(), &written) {
                        (true, _) => 0,
                        (false, held) if !held.is_empty() => 1,
                        (false, _) => 2,
                    };

                    let writers = property.writers;

                    mir::Property {
                        name,
                        visibility,
                        declared_by,
                        written,
                        takes,
                        state,
                        writers,
                        nullable: false,
                        strict: false,
                        word: None,
                        set: None,
                    }
                });
                let mut properties: Vec<_> = properties.collect();
                if !self.script {
                    properties.extend(self.case_properties(used.declared));
                }

                let inherited = used.inherited.clone();
                // A text reads an enum's case by name, so its object holds what a program asks a function for.
                let held = self.script.then(|| self.case_fields(used.declared)).flatten();
                let (fields, cases, properties) = held.unwrap_or((fields, cases, properties));

                let parent = self.classes[used.declared].parent.and_then(|parent| self.class_named(parent));
                let parent = parent.map_or_else(Vec::new, |parent| self.classes[parent].full.to_vec());
                let restricted = self.restricted(used.declared);
                name.extend_from_slice(self.running.get(&used.declared).map_or(&[][..], Vec::as_slice));

                mir::Class {
                    keyed: None,
                    json: None,
                    writes: None,
                    value: None,
                    name,
                    fields,
                    late: self.unset_places(&used.properties),
                    methods,
                    cases,
                    exception,
                    cyclic,
                    shared: false,
                    destructs: self.method_of(used.declared, DESTRUCTOR).is_some(),
                    numbered: true,
                    properties,
                    inherited,
                    parent,
                    above: self.above(used.declared),
                    interface: false,
                    case_of: None,
                    restricted,
                    signatures: signatures.remove(&used.declared).unwrap_or_default(),
                    uses: self.uses_of(used.declared),
                    described: Vec::new(),
                }
            })
            .collect();
        for lambda in &self.lambdas {
            if let Some(class) = classes.get_mut(lambda.class.0) {
                class.name.clone_from(&lambda.name);
                class.value.clone_from(&lambda.text);
            }
            // The table of names finds a compiled class's methods by the class their functions name.
            let invoke = lambda.invoke.0.checked_sub(self.first).and_then(|place| functions.get_mut(place));
            if !self.script
                && let Some(invoke) = invoke
            {
                invoke.name = [lambda.name.as_slice(), b"::__invoke"].concat();
            }
        }
        if self.runs_text {
            classes.extend(self.interfaces());
            if self.reflects
                && self.mirrors
                && let Some(first) = classes.first_mut()
            {
                first.described = told;
            }
        }
        classes.extend(self.functions_taken()?);
        functions.extend(self.copiers());

        Ok((classes, functions))
    }

    /// The static properties the class declares or takes from a class above it, each with the class that declares it.
    fn static_properties(&self, declared: usize) -> Vec<(usize, &'program [u8])> {
        let mut found = Vec::new();
        for held in self.closure(declared) {
            for (_, member) in self.members_of(held) {
                let ClassLikeMember::Property(Property::Plain(property)) = member else {
                    continue;
                };
                if !property.modifiers.iter().any(Modifier::is_static) {
                    continue;
                }
                for item in property.items.iter() {
                    let name = match item {
                        PropertyItem::Abstract(item) => item.variable.name,
                        PropertyItem::Concrete(item) => item.variable.name,
                    };
                    found.push((held, name.strip_prefix(b"$").unwrap_or(name)));
                }
            }
        }

        found
    }

    /// The visibility of the static property that the function of the name reads or writes.
    fn static_visibility(&self, class: usize, name: &[u8]) -> Option<u8> {
        let written = name.strip_prefix(scope::STATIC_PROPERTY)?;
        let written = written.strip_suffix(b"=").unwrap_or(written);
        for (_, member) in self.members_of(class) {
            let ClassLikeMember::Property(Property::Plain(property)) = member else {
                continue;
            };
            let named = property.items.iter().any(|item| {
                let name = match item {
                    PropertyItem::Abstract(item) => item.variable.name,
                    PropertyItem::Concrete(item) => item.variable.name,
                };
                name.strip_prefix(b"$").unwrap_or(name) == written
            });
            if named && let Some(visibility) = visibility_of(property.modifiers.as_slice()) {
                return Some(visibility);
            }
        }

        None
    }

    /// The traits `class_uses` finds for the class and for each trait below it, by the names PHP shows.
    fn uses_of(&self, declared: usize) -> Vec<(Vec<u8>, Vec<Vec<u8>>)> {
        let mut found = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        let mut stack = vec![declared];
        while let Some(at) = stack.pop() {
            let held = &self.classes[at];
            if !seen.insert(at) || held.traits.is_empty() {
                continue;
            }
            let names: Vec<Vec<u8>> = held
                .traits
                .iter()
                .filter(|name| !extended::gives_cases(name))
                .map(|name| guarded::shown(name).to_vec())
                .collect();
            stack.extend(names.iter().filter_map(|name| self.class_named(name)));
            found.push((guarded::shown(held.full).to_vec(), names));
        }

        found
    }

    /// Each method function written for the class or one above it that not every code may call.
    fn restricted(&self, declared: usize) -> Vec<(mir::FunctionId, u8)> {
        let classes = self.closure(declared);
        let written = self.called.iter().enumerate().filter(|(_, (class, ..))| classes.contains(class));
        written
            .filter_map(|(place, (class, name, _))| {
                let Some(method) = self.find_method(*class, name) else {
                    return Some((mir::FunctionId(self.first + place), self.static_visibility(*class, name)?));
                };
                let visibility = visibility_of(method.modifiers.as_slice())?;

                Some((mir::FunctionId(self.first + place), visibility))
            })
            .collect()
    }

    /// What each method of each used class takes of a call by name, in a program that calls by name.
    fn signatures(&mut self) -> Result<Signatures, Unsupported> {
        let mut signatures = HashMap::default();
        if self.script || (self.named.is_empty() && !self.computed && !self.runs_text && !self.raises && !self.stubs) {
            return Ok(signatures);
        }
        for place in 0..self.used.len() {
            let declared = self.used[place].declared;
            if self.used[place].statics.is_some() {
                continue;
            }
            let classes = self.closure(declared);
            let written: Vec<_> = self
                .called
                .iter()
                .enumerate()
                .filter(|(_, (class, ..))| classes.contains(class))
                .map(|(place, (class, name, _))| (mir::FunctionId(self.first + place), *class, body_of(name).to_vec()))
                .collect();
            let mut taken = Vec::new();
            for (function, class, name) in written {
                // What makes an object takes what the constructor takes.
                let name = if name == NEW { CONSTRUCTOR.to_vec() } else { name };
                let held = self.method_of(class, &name);
                let Some((held, method)) = held else {
                    continue;
                };
                match self.taken(held, method) {
                    Ok(found) => taken.push((function, found)),
                    // What a call by name gives a parameter is left out where a default names a class no file declares.
                    Err(_) if self.stubs => {}
                    Err(unsupported) => return Err(unsupported),
                }
            }
            signatures.insert(declared, taken);
        }
        for lambda in &self.lambdas {
            if let Some(used) = self.used.get(lambda.class.0) {
                let mut taken = vec![(lambda.invoke, lambda.taken.clone())];
                taken.extend(lambda.body.map(|body| (body, lambda.taken.clone())));
                signatures.insert(used.declared, taken);
            }
        }

        Ok(signatures)
    }

    fn taken(&mut self, class: usize, method: &Method<'_>) -> Result<Vec<mir::Taken>, Unsupported> {
        let (kinds, _) = self.signature(class, method)?;
        let text = self.declaring(class, method.name.value).map_or(class, |(text, _)| text);
        let outer = self.enter((class, text));
        let written = self.method_written(class, method);
        let statements = match &method.body {
            MethodBody::Concrete(block) => block.statements.as_slice(),
            _ => &[],
        };
        let taken = self.taken_of(&written, &method.parameter_list, statements, kinds);
        self.enter(outer);

        taken
    }

    /// What a call by name gives each parameter, read where the parameters are written.
    fn taken_of(
        &mut self,
        of: &[u8],
        parameters: &FunctionLikeParameterList<'_>,
        statements: &[Statement<'_>],
        kinds: Vec<Kind>,
    ) -> Result<Vec<mir::Taken>, Unsupported> {
        parameters
            .parameters
            .iter()
            .zip(kinds)
            .enumerate()
            .map(|(position, (parameter, kind))| {
                let object = match kind {
                    (Type::Object, Some(wanted)) => self.class_check(of, parameter, position, wanted)?,
                    _ => None,
                };
                let hint = parameter.hint.as_ref();
                // The runtime checks the class of each object a variadic parameter gathers by the names it writes.
                let written = match hint {
                    Some(hint) if parameter.ellipsis.is_some() => self.property_type_written(hint),
                    hint => hint.map_or_else(Vec::new, type_written),
                };
                // A call by name writes a variable back as it ends, so none passes a parameter whose reference the
                // function keeps. None gathers into a variadic one whose class no name tells.
                let unnamed = parameter.ellipsis.is_some() && names_no_class(&written);
                let referenced = parameter.ampersand.is_some();
                let kept = referenced
                    && (parameter.ellipsis.is_some() || self.closure_keeps(statements, parameter.variable.name));
                if kept || unnamed {
                    let name = parameter.variable.name.to_vec();
                    return Ok(mir::Taken { name, written, mask: Some(0), default: None, object: None, convert: None });
                }
                let mut name = parameter.variable.name.to_vec();
                if referenced {
                    name.insert(0, b'&');
                }
                let default = match &parameter.default_value {
                    Some(default) if referenced => {
                        let value = self.standing(default.value, (Type::Mixed, None))?;

                        Some(Self::referenced_default(value, Type::Mixed))
                    }
                    Some(default) => Some(self.standing(default.value, kind)?),
                    // A variadic parameter gathers what the call gives from its place on, and none as an empty array.
                    None if parameter.ellipsis.is_some() => {
                        name.splice(0..0, *b"...");
                        let none = mir::Expression::ArrayOf(Vec::new());
                        Some(if kind.0 == Type::Mixed { boxed(Type::Array, none) } else { none })
                    }
                    None => None,
                };

                Ok(mir::Taken { name, written, mask: hint.and_then(mask), default, object, convert: None })
            })
            .collect()
    }

    /// Whether the class, or one it extends, extends a class that neither a file nor PHP declares.
    fn orphaned(&self, declared: usize) -> bool {
        let mut at = declared;
        while let Some(parent) = self.classes[at].parent {
            let Some(above) = self.class_named(parent) else {
                let parent = parent.strip_prefix(b"\\").unwrap_or(parent);

                return !(classes::is_runtime_class(parent) || classes::is_std_class(parent));
            };
            at = above;
        }

        false
    }

    /// Has every method a call by name can reach written, of each class that is used.
    fn reach_by_name(&mut self) -> Result<(), Unsupported> {
        self.reach_functions_by_name();
        self.reach_case_words();
        // The runtime calls a class's `__get` and its like by name, wherever a property is reached by name.
        self.name_overloading();
        // A read by name throws PHP's `Error` for a property nothing has written.
        let mut held = self.used.iter().flat_map(|used| &used.properties);
        let reads = self.named_reads.get() || self.computed || self.runs_text || self.reflects || self.unserializes;
        // A property with no type that an `unset` removes is read through the runtime wherever it is read.
        self.raises |=
            !self.script && held.any(|property| (reads || property.written.is_empty()) && self.may_be_unset(property));
        let asked = self.computed || self.runs_text || self.raises || self.unserializes;
        if self.script || (self.named.is_empty() && !asked) {
            return Ok(());
        }
        // A text or the runtime makes PHP's exceptions from the program's own classes, so a `catch` of the program takes them.
        if self.runs_text || self.raises {
            for declared in 0..self.classes.len() {
                let described = self.reflects && self.classes[declared].file != BUILT_IN;
                let Some(node) = self.classes[declared].class else {
                    // A value may name an enum, and then call what every enum has.
                    if described && self.classes[declared].enumeration.is_some() {
                        self.use_class(declared)?;
                    }
                    continue;
                };
                // PHP loads no class whose parent no file declares, so no name reaches one.
                if !(described || self.classes[declared].file == BUILT_IN) || self.orphaned(declared) {
                    continue;
                }
                self.use_class(declared)?;
                if node.modifiers.iter().any(Modifier::is_abstract) {
                    continue;
                }
                self.made.insert(declared);
                self.function_of(declared, NEW);
            }
        }
        // A class of the program's own may be made with no constructor run, and `unserialize` calls what restores it.
        if self.unserializes {
            let restorers: [&[u8]; 4] = [b"__unserialize", b"__wakeup", b"__serialize", b"__sleep"];
            self.named.extend(restorers.map(<[u8]>::to_vec));
        }
        if self.unserializes || self.named.contains(b"newinstancewithoutconstructor".as_slice()) {
            for declared in 0..self.classes.len() {
                let Some(node) = self.classes[declared].class.filter(|_| self.classes[declared].file != BUILT_IN)
                else {
                    continue;
                };
                if node.modifiers.iter().any(Modifier::is_abstract) {
                    continue;
                }
                self.use_class(declared)?;
                self.made.insert(declared);
                self.function_of(declared, BARE);
            }
        }
        // Text may name any method of a class the program only calls statically, so that class holds them too.
        if self.runs_text {
            let called = self.called.iter().map(|(class, ..)| *class);
            // A function outside a class is written in no class, and an interface has no objects to hold its constant.
            let called = called.filter(|class| !self.classes[*class].name.is_empty());
            let called: Vec<usize> = called.filter(|class| self.classes[*class].has_objects()).collect();
            for class in called {
                self.use_class(class)?;
            }
        }
        self.use_constant_holders()?;
        // A check of a `private` or `protected` method follows each class's parent, so the table needs every one.
        let mut place = 0;
        while let Some(used) = self.used.get(place) {
            let parent = self.classes[used.declared].parent.and_then(|parent| self.class_named(parent));
            if used.statics.is_none()
                && let Some(parent) = parent
            {
                self.use_class(parent)?;
            }
            place += 1;
        }
        for place in 0..self.used.len() {
            if self.used[place].statics.is_some() {
                continue;
            }
            let declared = self.used[place].declared;
            let mut names = Vec::new();
            for held in self.closure(declared) {
                for (_, member) in self.members_of(held) {
                    if let ClassLikeMember::Method(method) = member {
                        names.push(method.name.value);
                    }
                }
            }
            // Text may read and write each static property of the class by its name.
            if self.runs_text {
                for (held, property) in self.static_properties(declared) {
                    // A class that holds a static property the program cannot write is left to the refusal of its use.
                    let before = self.enter((held, held));
                    let writable = self.use_statics(held).is_ok();
                    self.enter(before);
                    if !writable {
                        continue;
                    }
                    for set in [false, true] {
                        let accessor = [scope::STATIC_PROPERTY, property, if set { b"=" } else { b"" }].concat();
                        let function = self.function_bound(held, &accessor, declared);
                        let inherited = &mut self.used[place].inherited;
                        if held != declared && !inherited.iter().any(|(_, held)| *held == function) {
                            inherited.push((accessor, function));
                        }
                    }
                }
            }
            self.reach_constants(place);
            self.reach_hooks(place);
            for name in names {
                let Some((held, method)) = self.method_of(declared, name) else {
                    continue;
                };
                let private = method.modifiers.iter().any(|m| matches!(m, Modifier::Private(_)));
                let abstracted = method.is_abstract() || matches!(method.body, MethodBody::Abstract(_));
                // Text runs in the scope of the method that runs it, so it may call that class's private methods.
                // A parent's private `__destruct` ends an object of a class below it too.
                let reached = !private || name.eq_ignore_ascii_case(DESTRUCTOR);
                let called =
                    self.runs_text || self.computed || (reached && self.named.contains(&name.to_ascii_lowercase()));
                if !abstracted && called {
                    let function = self.function_bound(held, name, declared);
                    let inherited = &mut self.used[place].inherited;
                    if held != declared && !inherited.iter().any(|(_, held)| *held == function) {
                        inherited.push((name.to_vec(), function));
                    }
                }
            }
        }

        Ok(())
    }

    fn refuse<T>(&self, node: &impl HasSpan, construct: &'static str) -> Result<T, Unsupported> {
        Err(Unsupported { file: self.file.to_owned(), offset: node.span().start.offset, construct })
    }

    fn unsupported(&self, construct: &'static str) -> Unsupported {
        Unsupported { file: self.file.to_owned(), offset: 0, construct }
    }

    /// The class of the full name.
    fn class_named(&self, full: &[u8]) -> Option<usize> {
        let full = full.strip_prefix(b"\\").unwrap_or(full);

        self.by_name.at(&self.classes, full)
    }

    /// The class an identifier of the class being written names.
    fn class_at(&self, name: &Identifier<'program>) -> Option<usize> {
        let unit = self.classes.get(self.text)?.unit;

        self.class_named(full_name(self.names.get(unit)?, name))
    }

    /// A property's type as PHP writes it, each name by its full one.
    fn property_type_written(&self, hint: &Hint<'program>) -> Vec<u8> {
        match hint {
            Hint::Parenthesized(inner) => self.property_type_written(inner.hint),
            Hint::Nullable(inner) => [b"?".as_slice(), &self.property_type_written(inner.hint)].concat(),
            Hint::Union(union) => {
                [self.property_type_written(union.left), self.property_type_written(union.right)].join(&b'|')
            }
            Hint::Identifier(name) => {
                let unit = self.classes.get(self.text).and_then(|class| self.names.get(class.unit));
                let full = unit.map_or_else(|| name.value(), |unit| full_name(unit, name));

                full.strip_prefix(b"\\").unwrap_or(full).to_vec()
            }
            _ => type_written(hint),
        }
    }

    /// The class written in place of a built-in one, where the expression names the built-in and the class being
    /// written extends it, so `ArrayIterator::next()` there is `parent::next()`.
    fn written_above(&self, node: &Expression<'_>) -> Option<usize> {
        let Expression::Identifier(name) = node else {
            return None;
        };
        let unit = self.names.get(self.classes.get(self.text)?.unit)?;
        let named = full_name(unit, name);
        let named = named.strip_prefix(b"\\").unwrap_or(named);

        self.closure(self.class).into_iter().filter(|&at| at != self.class).find(|&at| {
            extended::built_in_of(self.classes[at].full).is_some_and(|built_in| built_in.eq_ignore_ascii_case(named))
        })
    }

    /// The name of the program's class that the stub stands for, which is its name while the program runs.
    fn stub_of(&self, class: usize) -> Option<&[u8]> {
        let full = self.classes[class].full;

        self.outside.stubs.iter().find(|(stub, _)| stub.eq_ignore_ascii_case(full)).map(|(_, runs)| runs.as_slice())
    }

    /// The name PHP shows for the class, which is the program's own name for a stub.
    fn shown_class(&self, class: usize) -> Vec<u8> {
        self.stub_of(class).map_or_else(|| guarded::shown(self.classes[class].full).to_vec(), <[u8]>::to_vec)
    }

    /// The class `static` names: the one this method is written for, or the one being read where that is no class of
    /// its own, as a default another class's call reads is.
    fn class_named_by_static(&self) -> usize {
        if self.closure(self.bound).contains(&self.class) { self.bound } else { self.class }
    }

    /// The class of an expression that names one, as `new` and `::` do.
    fn class_of_name(&self, node: &Expression<'_>) -> Result<usize, Unsupported> {
        match node {
            Expression::Self_(_) => Ok(self.class),
            Expression::Static(_) => Ok(self.class_named_by_static()),
            Expression::Parent(_) => match self.parent_of(self.class)? {
                Some(parent) => Ok(parent),
                None => self.refuse(node, "`parent` in a class with none"),
            },
            Expression::Identifier(name) => match self.class_at(name) {
                Some(class) => Ok(class),
                None => self.refuse(node, "A class that no file declares"),
            },
            _ => self.refuse(node, "A computed class"),
        }
    }

    fn kind(&self, node: &impl HasSpan, hint: Option<&Hint<'_>>) -> Result<Kind, Unsupported> {
        let kind = match hint {
            Some(Hint::Integer(_)) => Type::Int,
            Some(Hint::Float(_)) => Type::Float,
            Some(Hint::Bool(_)) => Type::Bool,
            Some(Hint::String(_)) => Type::Text,
            Some(Hint::Array(_)) => Type::Array,
            Some(Hint::Self_(_) | Hint::Static(_)) => return Ok((Type::Object, Some(self.class))),
            Some(Hint::Parent(_)) => {
                return match self.parent_of(self.class)? {
                    Some(parent) => Ok((Type::Object, Some(parent))),
                    None => self.refuse(node, "`parent` in a class with none"),
                };
            }
            Some(Hint::Identifier(name)) if is_closure(name.value()) => Type::Mixed,
            Some(Hint::Identifier(name)) => match self.class_at(name) {
                Some(class) if self.unloadable(class).is_none() => return Ok((Type::Object, Some(class))),
                // A type may name a class no program loads, which the value it holds is checked against.
                _ => Type::Mixed,
            },
            None | Some(Hint::Mixed(_) | Hint::Never(_)) => Type::Mixed,
            Some(hint) if is_checked(hint) => Type::Mixed,
            _ => return self.refuse(node, "A parameter, property or return of this type"),
        };

        Ok((kind, None))
    }

    /// The check of a declared type that a value of any type runs, none where the type takes any value.
    fn check_of(&self, hint: Option<&Hint<'_>>) -> Option<u64> {
        // A class a file declares is the one its name means, also where a built-in one has that name.
        let hint = hint.filter(|hint| match hint {
            Hint::Identifier(name) => {
                is_closure(name.value()) || self.class_at(name).is_none_or(|class| self.unloadable(class).is_some())
            }
            _ => is_checked(hint),
        })?;

        mask(hint).map(|mask| mask | self.classes[self.text].strict)
    }

    /// The check of a declared type in a script, where every value is one of any type, so a plain type is checked too.
    fn script_check_of(&self, hint: Option<&Hint<'_>>) -> Option<u64> {
        hint.and_then(mask).map(|mask| mask | self.classes[self.text].strict)
    }

    /// The class it extends, which a file must declare.
    fn parent_of(&self, declared: usize) -> Result<Option<usize>, Unsupported> {
        match self.classes[declared].parent {
            None => Ok(None),
            Some(name) => match self.class_named(name) {
                Some(parent) => Ok(Some(parent)),
                // A program of PHP# names a class a package declares, whose parent another package may leave out.
                None if self.stubs => Ok(None),
                None => {
                    let construct = "A class that extends one no file declares";
                    let declared = &self.classes[declared];
                    let extends = declared.class.and_then(|class| class.extends.as_ref());
                    let offset = extends.map_or(0, |extends| extends.span().start.offset);

                    Err(Unsupported { file: declared.file.to_owned(), offset, construct })
                }
            },
        }
    }

    /// The class or interface itself, then each class it extends and each interface it implements, and theirs.
    fn closure(&self, declared: usize) -> Vec<usize> {
        self.by_name.closure(declared, || self.walked_above(declared))
    }

    /// The classes of the class or below it, itself among them, in their order.
    fn below(&self, declared: usize) -> Vec<usize> {
        self.by_name.below(self.classes.len(), |at| self.closure(at), declared)
    }

    fn walked_above(&self, declared: usize) -> Vec<usize> {
        let mut found = vec![declared];
        let mut read = 0;
        while let Some(next) = found.get(read).copied() {
            let held = &self.classes[next];
            for name in held.parent.iter().chain(&held.implements) {
                if let Some(above) = self.class_named(name)
                    && !found.contains(&above)
                {
                    found.push(above);
                }
            }
            read += 1;
        }

        found
    }

    fn above(&self, declared: usize) -> Vec<Vec<u8>> {
        let mut found: Vec<Vec<u8>> = Vec::new();
        for at in self.closure(declared) {
            let held = &self.classes[at];
            if at != declared {
                found.push(held.full.to_vec());
            }
            found.extend(held.implements.iter().map(|name| name.strip_prefix(b"\\").unwrap_or(name).to_vec()));
            found.extend(extended::built_in_of(held.full).map(<[u8]>::to_vec));
            if held.name == b"Closure" {
                found.push(b"Closure".to_vec());
            }
            if held.enumeration.is_some() {
                found.push(b"UnitEnum".to_vec());
                if self.cases_of(at).first().is_some_and(|case| matches!(case.item, EnumCaseItem::Backed(_))) {
                    found.push(b"BackedEnum".to_vec());
                }
            }
            if self.find_method(at, b"__toString").is_some() {
                found.push(b"Stringable".to_vec());
            }
        }
        let walked =
            |name: &Vec<u8>| name.eq_ignore_ascii_case(b"Iterator") || name.eq_ignore_ascii_case(b"IteratorAggregate");
        if found.iter().any(walked) {
            found.push(b"Traversable".to_vec());
        }
        found.sort_unstable();
        found.dedup();

        found
    }

    fn instance_of(&mut self, body: &mut Body, binary: &Binary<'_>) -> Result<(mir::Expression, Type), Unsupported> {
        let named = |at: usize| self.classes[at].full.to_vec();
        let name = match binary.rhs {
            Expression::Self_(_) => Some(named(self.text)),
            Expression::Static(_) => Some(named(self.class_of_name(binary.rhs)?)),
            Expression::Identifier(identifier) => {
                let unit = self.classes[self.text].unit;
                let name = full_name(&self.names[unit], identifier);
                Some(name.strip_prefix(b"\\").unwrap_or(name).to_vec())
            }
            Expression::Parent(_) => match self.parent_of(self.text)? {
                Some(parent) => Some(named(parent)),
                None => return self.refuse(binary.rhs, "A `parent` of a class that extends none"),
            },
            _ => None,
        };
        let (value, kind) = self.value(body, binary.lhs)?;
        let value = boxed(kind, value);
        let class = match name {
            Some(name) => boxed(Type::Text, mir::Expression::Text(name)),
            None => {
                self.raises = true;
                self.value_of(body, binary.rhs, Type::Mixed)?
            }
        };

        Ok((mir::Expression::InstanceOf(Box::new(value), Box::new(class)), Type::Bool))
    }

    fn interfaces(&self) -> impl Iterator<Item = mir::Class> {
        (0..self.classes.len()).filter(|at| self.is_interface(*at)).map(|at| mir::Class {
            keyed: None,
            json: None,
            writes: None,
            value: None,
            name: self.classes[at].full.to_vec(),
            above: self.above(at),
            destructs: false,
            interface: true,
            case_of: None,
            fields: Vec::new(),
            late: Vec::new(),
            methods: Vec::new(),
            cases: Vec::new(),
            exception: None,
            cyclic: false,
            shared: false,
            numbered: false,
            properties: Vec::new(),
            inherited: Vec::new(),
            parent: Vec::new(),
            restricted: Vec::new(),
            signatures: Vec::new(),
            uses: Vec::new(),
            described: Vec::new(),
        })
    }

    /// The check of a value against the declared types `mask` names, whose `TypeError` says `told`.
    fn check(&mut self, mask: u64, value: mir::Expression, told: &[u8]) -> mir::Expression {
        self.raises = true;

        mir::Expression::Checked(mask, Box::new(value), told.to_vec(), Vec::new())
    }

    /// The value, checked where its place has a check.
    fn checked(&mut self, mask: Option<u64>, value: mir::Expression, told: &[u8]) -> mir::Expression {
        match mask {
            Some(mask) => self.check(mask, value, told),
            None => value,
        }
    }

    /// What ends a body that returns a value and reaches its end: `null` where it declares no type, and PHP's
    /// `TypeError` where it declares one, by a check no value passes.
    fn fallen_off(&mut self, of: &[u8], hint: Option<&Hint<'_>>) -> mir::Statement {
        let Some(hint) = hint else {
            return mir::Statement::Return(Some(mir::Expression::Null(Type::Mixed)));
        };
        let told = match hint {
            Hint::Never(_) => {
                let method = of.contains(&b':') && !of.starts_with(b"Closure@");
                let kind: &[u8] = if method { b"method" } else { b"function" };
                [of, b"(): never-returning ", kind, b" must not implicitly return"].concat()
            }
            _ => [of, b"(): Return value must be of type ", &type_written(hint), b", none returned"].concat(),
        };
        let thrown = self.check(0, mir::Expression::Null(Type::Mixed), &told);

        mir::Statement::Evaluate(thrown)
    }

    /// A method as PHP's messages write it, `Class::method`.
    fn method_written(&self, class: usize, method: &Method<'_>) -> Vec<u8> {
        [self.classes[class].full, b"::", method.name.value].concat()
    }

    /// The value of any type as an object of the class, which PHP checks while the program runs.
    fn instance(&mut self, wanted: usize, value: mir::Expression, told: &[u8]) -> Result<mir::Expression, Unsupported> {
        let ids = self.made_of(wanted)?;
        self.raises = true;
        let name = self.classes[wanted].full.to_vec();

        Ok(mir::Expression::Instance(Box::new(value), ids, name, told.to_vec()))
    }

    /// PHP's `count` of an object of a `Countable` class, which its `count` method answers.
    fn counted(
        &mut self,
        body: &Body,
        node: &Expression<'_>,
        object: mir::Expression,
    ) -> Result<mir::Expression, Unsupported> {
        let class = self.class_of(body, &object);
        let countable = |class: &usize| {
            let named = |at: &usize| self.classes[*at].implements.iter();
            self.closure(*class).iter().flat_map(named).any(|name| name.eq_ignore_ascii_case(b"Countable"))
        };
        let Some(class) = class.filter(countable) else {
            return self.refuse(node, "A count of an object that is not `Countable`");
        };
        // An abstract class may declare no `count`, which each class that extends it then does.
        let Some((held, method)) = self.method_of(class, b"count") else {
            self.named.insert(b"count".to_vec());
            let name = Box::new(mir::Expression::Text(b"count".to_vec()));
            let call = mir::Expression::Named(name, vec![boxed(Type::Object, object)]);

            return Ok(mir::Expression::Cast(Type::Int, Box::new(self.located(node, call))));
        };
        let Some((returns, _)) = self.signature(held, method)?.1 else {
            return self.refuse(node, "A `count` method that returns nothing");
        };
        let by_object = self.is_interface(held) || method.is_abstract() || self.overridden(class, b"count");
        let call = if by_object {
            mir::Expression::Invoke(self.slot_of(held, b"count"), Some(returns), vec![object])
        } else {
            mir::Expression::Call(self.function_of(held, b"count"), vec![object])
        };
        // PHP casts what `count` returns to an `int`.
        Ok(match returns {
            Type::Int => call,
            other => mir::Expression::Cast(Type::Int, Box::new(boxed(other, call))),
        })
    }

    /// The method a class or interface has by the name, its own or one it inherits, and which declares it.
    fn method_of(&self, declared: usize, name: &[u8]) -> Option<(usize, &'program Method<'program>)> {
        let found = || self.closure(declared).into_iter().filter_map(|at| Some((at, self.find_method(at, name)?)));

        // A class's method, its own or one it extends, comes before an interface's declaration of it, wherever the
        // interface stands among what the class has.
        // So does one it extends, before the abstract one a trait asks for.
        let asked = |(at, method): &(usize, &Method<'_>)| {
            matches!(method.body, MethodBody::Abstract(_)) && self.declaring(*at, name).is_some_and(|(of, _)| of != *at)
        };
        found()
            .find(|held| !self.is_interface(held.0) && !asked(held))
            .or_else(|| found().find(|(at, _)| !self.is_interface(*at)))
            .or_else(|| found().next())
    }

    /// Whether a class below this one declares the method again, so the object's class picks which runs.
    fn overridden(&self, declared: usize, name: &[u8]) -> bool {
        self.below(declared).into_iter().any(|below| below != declared && self.find_method(below, name).is_some())
            || self.overridden_outside(declared, name)
    }

    /// Whether a class of the program of PHP# below the class declares the method again.
    fn overridden_outside(&self, declared: usize, name: &[u8]) -> bool {
        self.outside.methods.iter().any(|(class, method)| {
            method.eq_ignore_ascii_case(name)
                && self.class_named(class).is_some_and(|extended| self.closure(extended).contains(&declared))
        })
    }

    /// Whether a class of the program of PHP# below the class of the object declares the property again, so the
    /// program finds it by its name.
    pub(super) fn outside_property(&self, body: &Body, access: &mago_syntax::cst::PropertyAccess<'_>) -> bool {
        let mago_syntax::cst::ClassLikeMemberSelector::Identifier(name) = &access.property else {
            return false;
        };
        if self.outside.properties.is_empty() || !is_this(access.object) {
            return false;
        }
        let _ = body;

        self.outside.properties.iter().any(|(class, property)| {
            property == name.value
                && self.class_named(class).is_some_and(|extended| self.closure(extended).contains(&self.class))
        })
    }

    /// The call of a method PHP's `Throwable` gives every exception, on an exception that may be one `Sharp` throws,
    /// which has no table of PHP's methods, so the runtime answers by the object it is.
    fn thrown_call(
        &mut self,
        held: usize,
        name: &[u8],
        arguments: &[mir::Expression],
        returns: Option<Kind>,
    ) -> Option<mir::Expression> {
        let full = self.classes[held].full;
        let thrown: [&[u8]; 3] = [b"Throwable", b"Exception", b"Error"];
        let method = name.to_ascii_lowercase();
        let given: [&[u8]; 5] = [b"getmessage", b"getfile", b"getline", b"getcode", b"gettraceasstring"];
        if !thrown.iter().any(|class| full.eq_ignore_ascii_case(class)) || !given.contains(&method.as_slice()) {
            return None;
        }
        let object = boxed(Type::Object, arguments.first()?.clone());
        // An exception of a class of the program answers by the method it has, which a call by name reaches.
        self.named.insert(method.clone());
        let call = mir::Expression::Runtime(
            "sharp_throwable_method",
            Type::Mixed,
            vec![object, mir::Expression::Text(method)],
        );

        Some(match returns.map(|kind| kind.0) {
            Some(Type::Mixed) | None => call,
            Some(kind) => mir::Expression::Cast(kind, Box::new(call)),
        })
    }

    /// The slot of a method the object's class picks.
    fn slot_of(&mut self, declared: usize, name: &[u8]) -> usize {
        let first = self.closure(declared).into_iter().rfind(|at| self.find_method(*at, name).is_some());
        let first = first.unwrap_or(declared);
        let place = self.slots.iter().position(|(at, called)| *at == first && called.eq_ignore_ascii_case(name));

        place.unwrap_or_else(|| {
            self.slots.push((first, name.to_vec()));
            self.slots.len() - 1
        })
    }

    /// The table of each class that has objects: the function each slot runs on them.
    fn fill_tables(&mut self) -> Result<Vec<Vec<Option<mir::FunctionId>>>, Unsupported> {
        let mut tables = Vec::new();
        for place in 0..self.used.len() {
            let class = self.used[place].declared;
            let implements = if self.made.contains(&class) { self.closure(class) } else { Vec::new() };
            let mut table = Vec::new();
            for slot in 0..self.slots.len() {
                let (declaring, name) = self.slots[slot].clone();
                if !implements.contains(&declaring) {
                    table.push(None);
                    continue;
                }
                let found = self.method_of(class, &name).filter(|(_, method)| !method.is_abstract());
                let Some((held, _)) = found else {
                    // A class the program names may be one a call never makes, which has no such method.
                    if self.stubs {
                        table.push(None);
                        continue;
                    }
                    return Err(self.unsupported("A method an object's class does not have"));
                };
                let bridged = match self.same_signature(declaring, held, &name) {
                    // The bridge gives each value as the type the other takes, or throws where it has no such type.
                    Err(_) if self.stubs => true,
                    bridged => bridged?,
                };
                let function = if bridged {
                    self.bridge_of(declaring, held, &name, class)
                } else {
                    self.function_bound(held, &name, class)
                };
                table.push(Some(function));
            }
            tables.push(table);
        }

        Ok(tables)
    }

    /// Refuses a method that takes or gives other than the interface's, which a call through the interface passes. A
    /// method may take more parameters, each with a default, and then a bridge calls it. Says whether one does.
    fn same_signature(&mut self, interface: usize, class: usize, name: &[u8]) -> Result<bool, Unsupported> {
        self.file = self.classes[class].file;
        let found = (self.method_of(interface, name), self.find_method(class, name));
        let (Some((interface, declared)), Some(method)) = found else {
            return Err(self.unsupported("A method the class does not declare itself"));
        };
        let (wanted, given) = (self.signature(interface, declared)?, self.signature(class, method)?);
        let held = |signature: &(Vec<Kind>, Option<Kind>)| {
            let parameters: Vec<Type> = signature.0.iter().map(|kind| kind.0).collect();
            (parameters, signature.1.map(|kind| kind.0))
        };
        let (wanted, given) = (held(&wanted), held(&given));
        let extra = given.0.len().saturating_sub(wanted.0.len());
        let leaves_out = method.parameter_list.parameters.iter().skip(wanted.0.len());
        // A method that gives nothing back through an interface's `void`, as one that never returns does, is bridged.
        let silenced = wanted.1.is_none() && given.1.is_some();
        if (wanted.1 != given.1 && !silenced)
            || given.0.len() < wanted.0.len()
            || given.0[..wanted.0.len()] != wanted.0[..]
            || leaves_out.clone().any(|parameter| parameter.default_value.is_none())
        {
            return Err(self.unsupported("A method whose signature differs from its interface's"));
        }

        Ok(extra > 0 || silenced)
    }

    /// The method the class declares by the name.
    fn find_method(&self, class: usize, name: &[u8]) -> Option<&'program Method<'program>> {
        self.declaring(class, name).map(|(_, method)| method)
    }

    /// The method the class has by the name, its own or a trait's, and the declaration whose text holds it.
    fn declaring(&self, class: usize, name: &[u8]) -> Option<(usize, &'program Method<'program>)> {
        let declared = self.classes.get(class)?;
        let own = declared.members.iter().find_map(|member| match member {
            ClassLikeMember::Method(method) if method.name.value.eq_ignore_ascii_case(name) => Some(method),
            _ => None,
        });

        own.map(|method| (class, method))
            .or_else(|| declared.traits.iter().find_map(|used| self.declaring(self.class_named(used)?, name)))
    }

    /// Each member of the class, after those of the traits it uses, with the declaration whose text holds it.
    fn members_of(&self, class: usize) -> Vec<(usize, &'program ClassLikeMember<'program>)> {
        let declared = &self.classes[class];
        let traits = declared.traits.iter().filter_map(|used| self.class_named(used));
        let mut members: Vec<_> = traits.flat_map(|used| self.members_of(used)).collect();
        members.extend(declared.members.iter().map(|member| (class, member)));

        members
    }

    /// Reads the text of a declaration for a class, and gives what to read again after.
    fn enter(&mut self, (class, text): (usize, usize)) -> (usize, usize) {
        let before = (std::mem::replace(&mut self.class, class), std::mem::replace(&mut self.text, text));
        self.file = self.classes[text].file;

        before
    }

    /// The parameter types and the return type of the method, none for `void`.
    fn signature(&mut self, class: usize, method: &Method<'_>) -> Result<(Vec<Kind>, Option<Kind>), Unsupported> {
        let text = self.declaring(class, method.name.value).map_or(class, |(text, _)| text);
        let outer = self.enter((class, text));
        let parameters = method
            .parameter_list
            .parameters
            .iter()
            .map(|parameter| self.parameter_kind(parameter))
            .collect::<Result<Vec<_>, _>>();
        let returns = match method.return_type_hint.as_ref().map(|hint| &hint.hint) {
            Some(Hint::Void(_)) => Ok(None),
            None if method.name.value.eq_ignore_ascii_case(CONSTRUCTOR) => Ok(None),
            hint => self.kind(method, hint).map(Some),
        };
        self.enter(outer);
        // A call of a compiled method with `yield` gives a `Generator`, which the interpreter makes.
        if !self.script && generator::yields(Node::Method(method)) {
            return Ok((parameters?, Some((Type::Mixed, None))));
        }
        let returns = self.returned_as_above(class, method.name.value, returns?)?;

        Ok((parameters?, returns))
    }

    /// The class's place in the middle form, with its properties.
    fn use_class(&mut self, declared: usize) -> Result<mir::ClassId, Unsupported> {
        if let Some(place) = self.used.iter().position(|used| used.declared == declared && used.statics.is_none()) {
            return Ok(mir::ClassId(place));
        }
        let place = self.used.len();
        // A property may hold an object of its own class.
        self.used.push(Used {
            declared,
            properties: Vec::new(),
            statics: None,
            first_values: Vec::new(),
            inherited: Vec::new(),
        });
        let outer = self.enter((declared, declared));
        let properties = self.properties(declared);
        self.enter(outer);
        if self.classes[declared].enumeration.is_some() {
            self.made.insert(declared);
        }
        match properties {
            Ok(properties) => self.used[place].properties = properties,
            // The next use of the class is refused too.
            Err(unsupported) => {
                self.used.truncate(place);

                return Err(unsupported);
            }
        }

        Ok(mir::ClassId(place))
    }

    /// The one object that holds the static properties a class declares, as a class of its own.
    fn use_statics(&mut self, declared: usize) -> Result<mir::ClassId, Unsupported> {
        if let Some(place) = self.used.iter().position(|used| used.declared == declared && used.statics.is_some()) {
            return Ok(mir::ClassId(place));
        }
        let declared_by = self.classes[declared].full;
        let members = self.members_of(declared);
        let outer = self.enter((declared, declared));
        let mut fields = Vec::new();
        let mut starting = Vec::new();
        for (text, member) in members {
            self.enter((declared, text));
            let ClassLikeMember::Property(Property::Plain(property)) = member else {
                continue;
            };
            if !property.modifiers.iter().any(Modifier::is_static) {
                continue;
            }
            let kind = self.kind(member, property.hint.as_ref())?;
            let public = !property
                .modifiers
                .iter()
                .any(|modifier| matches!(modifier, Modifier::Private(_) | Modifier::Protected(_)));
            for item in property.items.iter() {
                let (name, default) = match item {
                    PropertyItem::Abstract(item) => (item.variable.name, None),
                    PropertyItem::Concrete(item) => (item.variable.name, Some(item.value)),
                };
                let name = name.strip_prefix(b"$").unwrap_or(name);
                // The word the field starts as. A value of any type starts as zero, which is null.
                let typed = property.hint.as_ref().filter(|_| default.is_none());
                let field = Rc::new(Field {
                    name,
                    kind,
                    default,
                    text: self.text,
                    public,
                    private: !public,
                    writers: 0,
                    declared_by,
                    check: None,
                    written: typed.map(type_written).unwrap_or_default(),
                    classes: Vec::new(),
                });
                let (start, first) = match (default, kind.0) {
                    // A property some `&` binds starts as a shared value of its default, made when it is first used.
                    _ if self.celled(&field) => {
                        let cell = match default {
                            Some(default) => {
                                let value = self.standing(default, kind)?;
                                self.stored(&field, value)
                            }
                            None => {
                                let nothing = vec![mir::Expression::Null(Type::Mixed)];
                                mir::Expression::Runtime("sharp_shared_new", Type::Object, nothing)
                            }
                        };
                        (0, Some(cell))
                    }
                    (None, Type::Mixed) if typed.is_some() => (0, Some(unset::unwritten())),
                    (None | Some(Expression::Literal(Literal::Null(_))), Type::Mixed) => (0, None),
                    (Some(Expression::Literal(Literal::False(_))), Type::Bool) => (0, None),
                    (Some(Expression::Literal(Literal::True(_))), Type::Bool) => (1, None),
                    (Some(Expression::Literal(Literal::Integer(integer))), Type::Int) => {
                        (integer.value.and_then(|value| i64::try_from(value).ok()).unwrap_or_default(), None)
                    }
                    (Some(default), _) if self.script => {
                        let value = self.standing(default, kind)?;
                        starting.push((name, value));
                        (0, None)
                    }
                    (Some(default), _) => (0, Some(self.standing(default, kind)?)),
                    // Its place starts as null, which a read of it finds before the first write.
                    (None, _) => (0, None),
                };
                fields.push((start, field, first));
            }
        }
        self.enter(outer);
        // The fields that start as something come first, since the rest of a case starts as zero.
        fields.sort_by_key(|(start, ..)| *start == 0);
        let starts = fields.iter().map(|(start, ..)| *start).take_while(|start| *start != 0).collect();
        let mut properties = Vec::new();
        let mut first_values = Vec::new();
        for (index, (_, field, first)) in fields.into_iter().enumerate() {
            first_values.extend(first.map(|value| (index, value)));
            properties.push(field);
        }
        if !first_values.is_empty() {
            properties.push(scope::started(declared_by));
        }
        let statics = Some(starts);
        let id = mir::ClassId(self.used.len());
        for (name, value) in starting {
            if let Some(at) = properties.iter().position(|property| property.name == name) {
                let set = mir::Expression::SetField(Box::new(mir::Expression::Statics(id)), id, at, Box::new(value));
                self.static_starts.push(mir::Statement::Evaluate(set));
            }
        }
        self.used.push(Used { declared, properties, statics, first_values, inherited: Vec::new() });

        Ok(mir::ClassId(self.used.len() - 1))
    }

    fn is_abstract(&self, declared: usize) -> bool {
        self.classes[declared].class.is_some_and(|node| node.modifiers.iter().any(Modifier::is_abstract))
    }

    fn is_interface(&self, declared: usize) -> bool {
        !self.classes[declared].is_class() && self.classes[declared].enumeration.is_none()
    }

    /// The cases of an enum, none for a class and an interface.
    fn cases_of(&self, declared: usize) -> Vec<&'program EnumCase<'program>> {
        let Some(node) = self.classes[declared].enumeration else {
            return Vec::new();
        };

        node.members
            .iter()
            .filter_map(|member| match member {
                ClassLikeMember::EnumCase(case) => Some(case),
                _ => None,
            })
            .collect()
    }

    /// The function that gives a case's `value` or `name`, which picks by which case the object is.
    fn case_word(&mut self, class: usize, name: &[u8]) -> Result<mir::Function, Unsupported> {
        let id = self.use_class(class)?;
        let mut body = Body::default();
        let this = body.temporary((Type::Object, Some(class)));
        let mut words = Vec::new();
        let mut returns = Type::Text;
        for case in self.cases_of(class) {
            let word = match (&case.item, name) {
                (item, NAME_OF_CASE) => mir::Expression::Text(item.name().value.to_vec()),
                (EnumCaseItem::Backed(item), _) => {
                    let (value, kind) = self.standing_value(item.value)?;
                    returns = kind;
                    value
                }
                _ => return Err(self.unsupported("The value of a case that has none")),
            };
            words.push(word);
        }
        let Some(last) = words.pop() else {
            return Err(self.unsupported("An enum with no case"));
        };
        let mut statements: Vec<_> = words
            .into_iter()
            .enumerate()
            .map(|(index, word)| {
                let case = mir::Expression::Case(id, index);
                let this = mir::Expression::Local(this);
                let same = mir::Expression::Binary(mir::Binary::Equal, Type::Object, Box::new(this), Box::new(case));

                mir::Statement::If {
                    condition: same,
                    then: vec![mir::Statement::Return(Some(word))],
                    otherwise: Vec::new(),
                }
            })
            .collect();
        statements.push(mir::Statement::Return(Some(last)));

        Ok(self.written(class, name, 1, body, Some((returns, None)), statements))
    }

    /// Has the functions that give a case's `name` and `value` written for each enum used, which a read of the case
    /// by name runs. A text's case holds the two instead.
    fn reach_case_words(&mut self) {
        if self.script {
            return;
        }
        let used: Vec<usize> = self.used.iter().map(|used| used.declared).collect();
        for declared in used {
            for (word, _) in self.case_words(declared) {
                self.function_of(declared, word);
            }
        }
    }

    /// The function that gives each property of a case of the class, under the property's name. None for no enum.
    fn case_words(&self, declared: usize) -> Vec<(&'static [u8], &'static [u8])> {
        let cases = self.cases_of(declared);
        let mut words = Vec::new();
        if let Some(first) = cases.first() {
            words.push((NAME_OF_CASE, b"name".as_slice()));
            if matches!(first.item, EnumCaseItem::Backed(_)) {
                words.push((VALUE_OF_CASE, b"value".as_slice()));
            }
        }

        words
    }

    /// The properties of a case of the class, which its functions give.
    fn case_properties(&self, declared: usize) -> Vec<mir::Property> {
        let property = |(word, name): (&[u8], &[u8])| {
            let at = self.called.iter().position(|(class, held, ..)| *class == declared && held == word)?;
            let (declared_by, written) = (self.classes[declared].full.to_vec(), Vec::new());
            let word = Some(mir::FunctionId(self.first + at));

            let (name, takes) = (name.to_vec(), Vec::new());

            Some(mir::Property {
                name,
                visibility: 0,
                declared_by,
                written,
                takes,
                state: 0,
                writers: unset::ONCE,
                nullable: false,
                strict: false,
                word,
                set: None,
            })
        };

        self.case_words(declared).into_iter().filter_map(property).collect()
    }

    /// Who the modifiers let write a property of the class: nobody after its first write for a `readonly` one, and
    /// its class or those below for one with a narrower `set`.
    fn writers(&self, declared: usize, modifiers: &[Modifier<'_>]) -> u8 {
        let readonly = |modifier: &Modifier<'_>| matches!(modifier, Modifier::Readonly(_));
        let class = self.classes[declared].class;
        if modifiers.iter().any(readonly) || class.is_some_and(|node| node.modifiers.iter().any(readonly)) {
            return unset::ONCE;
        }

        modifiers.iter().fold(0, |writers, modifier| match modifier {
            Modifier::PrivateSet(_) => 2,
            Modifier::ProtectedSet(_) => 1,
            _ => writers,
        })
    }

    /// The `value` or the `name` of an enum's case, or none when the access reads neither.
    fn case_read(&mut self, body: &mut Body, access: &Access<'_>) -> Result<Option<Value>, Unsupported> {
        let Access::Property(access) = access else {
            return Ok(None);
        };
        let ClassLikeMemberSelector::Identifier(name) = &access.property else {
            return Ok(None);
        };
        let word = match name.value {
            b"value" => VALUE_OF_CASE,
            b"name" => NAME_OF_CASE,
            _ => return Ok(None),
        };
        let (object, class) = self.object(body, access.object)?;
        if self.classes[class].enumeration.is_none() {
            return Ok(None);
        }
        let backed = self.cases_of(class).first().map(|case| &case.item);
        let kind = match backed {
            Some(EnumCaseItem::Backed(item)) if word == VALUE_OF_CASE => self.standing_value(item.value)?.1,
            _ => Type::Text,
        };
        let function = self.function_of(class, word);

        Ok(Some((mir::Expression::Call(function, vec![object]), kind)))
    }

    /// The value of a class's constant, written where it is read.
    fn class_constant(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        access: &ClassConstantAccess<'_>,
    ) -> Result<Value, Unsupported> {
        let ClassLikeConstantSelector::Identifier(name) = &access.constant else {
            return self.refuse(expression, "A computed constant");
        };
        if let Expression::Identifier(named) = access.class
            && self.class_at(named).is_none()
            && let Some(unit) = self.classes.get(self.text).and_then(|class| self.names.get(class.unit))
        {
            let full = full_name(unit, named);
            // `::class` is the name, whether or not anything declares it.
            if name.value.eq_ignore_ascii_case(b"class") {
                let written = full.strip_prefix(b"\\").unwrap_or(full);

                return Ok((mir::Expression::Text(written.to_vec()), Type::Text));
            }
            if let Some(value) = classes::runtime_constant(full, name.value) {
                return Ok(value);
            }
            // A class of the program, which no file declares, gives its constant by the function `const$` names.
            if (self.script || self.stubs) && self.names_program_class(named) {
                let accessor = [b"const$".as_slice(), name.value].concat();

                return self.named_call(body, "sharp_call_static", &[full, &accessor], &[]);
            }
        }
        let class = match access.class {
            Expression::Parent(_) => match self.parent_of(self.class)? {
                Some(parent) => parent,
                None => return self.refuse(expression, "`parent` in a class with none"),
            },
            named => self.class_of_name(named)?,
        };
        if name.value.eq_ignore_ascii_case(b"class") {
            return Ok((mir::Expression::Text(self.shown_class(class)), Type::Text));
        }
        let case = self.cases_of(class).iter().position(|case| case.item.name().value == name.value);
        if let Some(index) = case {
            let id = self.use_class(class)?;
            return Ok((mir::Expression::Case(id, index), Type::Object));
        }
        let found = self.closure(class).into_iter().find_map(|held| {
            self.members_of(held).into_iter().rev().find_map(|(text, member)| {
                let ClassLikeMember::Constant(constant) = member else {
                    return None;
                };
                let item = constant.items.iter().find(|item| item.name.value == name.value)?;

                Some((held, text, item.value))
            })
        });
        let Some((held, text, value)) = found else {
            // A class written in place of a built-in one has that one's constants.
            let mut above = self.closure(class).into_iter();
            let built_in = above.find_map(|held| {
                let named = extended::built_in_of(self.classes[held].full)?;

                classes::runtime_constant(named, name.value)
            });
            if let Some(value) = built_in {
                return Ok(value);
            }

            return self.refuse(expression, "A constant the class does not declare");
        };
        let constant = (held, name.value.to_vec());
        if self.reading.contains(&constant) {
            return self.refuse(expression, "A constant whose value refers back to itself");
        }
        self.reading.push(constant);
        let outer = self.enter((held, text));
        let value = self.standing_value(value);
        self.enter(outer);
        self.reading.pop();

        value
    }

    fn properties(&mut self, declared: usize) -> Result<Vec<Rc<Field<'program>>>, Unsupported> {
        // An enum's cases hold nothing: a function gives each one's value.
        if self.classes[declared].enumeration.is_some() {
            return Ok(Vec::new());
        }
        if !self.classes[declared].is_class() {
            return Err(self.unsupported("An object of an interface"));
        }
        let public = |modifiers: &[Modifier<'_>]| {
            !modifiers.iter().any(|modifier| matches!(modifier, Modifier::Private(_) | Modifier::Protected(_)))
        };
        let declared_by = self.classes[declared].full;
        let inherited = match self.parent_of(declared)? {
            Some(parent) => self.properties(parent)?,
            None => Vec::new(),
        };
        let private =
            |modifiers: &[Modifier<'_>]| modifiers.iter().any(|modifier| matches!(modifier, Modifier::Private(_)));
        let mut properties: Vec<Rc<Field<'program>>> = Vec::new();
        for (text, member) in self.members_of(declared) {
            self.enter((declared, text));
            match member {
                ClassLikeMember::TraitUse(used) => {
                    let named = |name| self.name_written(name).is_some_and(|full| self.of_program(full));
                    if used.trait_names.iter().any(|name| self.class_at(name).is_none() && !named(name))
                        && self.unloadable(declared).is_none()
                    {
                        return self.refuse(member, "A trait no file declares");
                    }
                }
                ClassLikeMember::Property(Property::Plain(property)) => {
                    if property.modifiers.iter().any(Modifier::is_static) {
                        continue;
                    }
                    let kind = self.kind(member, property.hint.as_ref())?;
                    for item in property.items.iter() {
                        let (name, default) = match item {
                            PropertyItem::Abstract(item) => (item.variable.name, None),
                            PropertyItem::Concrete(item) => (item.variable.name, Some(item.value)),
                        };
                        let name = name.strip_prefix(b"$").unwrap_or(name);
                        let public = public(property.modifiers.as_slice());
                        let check = self.check_of(property.hint.as_ref());
                        let written =
                            property.hint.as_ref().map_or_else(Vec::new, |hint| self.property_type_written(hint));
                        let classes = match check {
                            Some(_) => self.script_classes(property.hint.as_ref())?,
                            None => Vec::new(),
                        };
                        let private = private(property.modifiers.as_slice());
                        properties.push(Rc::new(Field {
                            name,
                            kind,
                            default,
                            text: self.text,
                            public,
                            private,
                            writers: self.writers(declared, property.modifiers.as_slice()),
                            declared_by,
                            check,
                            written,
                            classes,
                        }));
                    }
                }
                ClassLikeMember::Property(Property::Hooked(property)) if self.script => {
                    properties.push(Rc::new(self.hooked_field(member, property, declared_by)?));
                }
                ClassLikeMember::Property(Property::Hooked(property)) => {
                    if !self.takes_hooks(declared, property) {
                        return self.refuse(member, "A property with hooks");
                    }
                    let kind = self.kind(member, property.hint.as_ref())?;
                    let (name, default) = match &property.item {
                        PropertyItem::Abstract(item) => (item.variable.name, None),
                        PropertyItem::Concrete(item) => (item.variable.name, Some(item.value)),
                    };
                    let check = self.check_of(property.hint.as_ref());
                    let classes = match check {
                        Some(_) => self.script_classes(property.hint.as_ref())?,
                        None => Vec::new(),
                    };
                    properties.push(Rc::new(Field {
                        name: name.strip_prefix(b"$").unwrap_or(name),
                        kind,
                        default,
                        text: self.text,
                        public: public(property.modifiers.as_slice()),
                        private: private(property.modifiers.as_slice()),
                        writers: self.writers(declared, property.modifiers.as_slice()),
                        declared_by,
                        check,
                        written: property.hint.as_ref().map_or_else(Vec::new, |hint| self.property_type_written(hint)),
                        classes,
                    }));
                }
                ClassLikeMember::Method(method) if method.name.value.eq_ignore_ascii_case(CONSTRUCTOR) => {
                    for parameter in method.parameter_list.parameters.iter() {
                        if parameter.modifiers.iter().next().is_none() {
                            continue;
                        }
                        let kind = self.kind(parameter, parameter.hint.as_ref())?;
                        let name = parameter.variable.name;
                        let name = name.strip_prefix(b"$").unwrap_or(name);
                        let public = public(parameter.modifiers.as_slice());
                        let check = self.check_of(parameter.hint.as_ref());
                        let written =
                            parameter.hint.as_ref().map_or_else(Vec::new, |hint| self.property_type_written(hint));
                        let classes = match check {
                            Some(_) => self.script_classes(parameter.hint.as_ref())?,
                            None => Vec::new(),
                        };
                        let private = private(parameter.modifiers.as_slice());
                        properties.push(Rc::new(Field {
                            name,
                            kind,
                            default: None,
                            text: self.text,
                            public,
                            private,
                            writers: self.writers(declared, parameter.modifiers.as_slice()),
                            declared_by,
                            check,
                            written,
                            classes,
                        }));
                    }
                }
                _ => {}
            }
        }

        // A child's properties follow its parent's, whose places a parent's method reads.
        let mut all = inherited;
        for property in properties {
            // A parent's private property keeps its place, and the class's own of the name takes another.
            match all.iter().rposition(|held| held.name == property.name) {
                Some(at) if !all[at].private => all[at] = property,
                _ => all.push(property),
            }
        }

        Ok(all)
    }

    /// The function's id, the same for each call of one method.
    fn function_of(&mut self, class: usize, name: &[u8]) -> mir::FunctionId {
        self.function_bound(class, name, class)
    }

    /// The method's function where `static` names `bound`. A method is written once more for each class below it
    /// that it is called on, where what it does depends on which that is.
    fn function_bound(&mut self, class: usize, name: &[u8], bound: usize) -> mir::FunctionId {
        let bound = if bound != class && self.uses_static(class, name, &mut Vec::new()) { bound } else { class };
        let place = self
            .called
            .iter()
            .position(|(called, method, held)| *called == class && *held == bound && method.eq_ignore_ascii_case(name));
        let place = place.unwrap_or_else(|| {
            self.called.push((class, name.to_vec(), bound));
            self.called.len() - 1
        });

        mir::FunctionId(self.first + place)
    }

    /// The name of a method written for a class below the one that declares it: that class's own where it takes the
    /// method from there, and one no code calls where it declares its own.
    fn bound_name(&self, class: usize, name: &[u8], bound: usize) -> Vec<u8> {
        let mut full = [self.classes[bound].full, b"::", name].concat();
        if self.method_of(bound, name).is_some_and(|(held, _)| held != class) {
            full.extend_from_slice(b"\0");
            full.extend_from_slice(self.classes[class].full);
        }

        full
    }

    /// Whether what the method does depends on the class it is called on: it says `static`, asks for the called
    /// class, or passes it on by `self::`, `parent::` or a private method of `$this`.
    fn uses_static(&self, class: usize, name: &[u8], seen: &mut Vec<(usize, Vec<u8>)>) -> bool {
        let Some(method) = self.find_method(class, name) else {
            return false;
        };
        if seen.iter().any(|(held, called)| *held == class && called.eq_ignore_ascii_case(name)) {
            return false;
        }
        seen.push((class, name.to_vec()));
        let node = Node::Method(method);
        // A script's call asks by its name, and runs as the class its method is written for.
        if names_static(node, !self.script) || returns_static(method) || scope::runs_text(node) {
            return true;
        }
        let mut passed = Vec::new();
        passed_on(node, &mut passed);

        passed.into_iter().any(|(by, called)| {
            let target = match by {
                Passed::Own | Passed::This => Some(class),
                Passed::Parent => self.parent_of(class).ok().flatten(),
            };
            let Some((held, method)) = target.and_then(|target| self.method_of(target, called)) else {
                return false;
            };
            let private = method.modifiers.iter().any(|m| matches!(m, Modifier::Private(_)));

            // `$this->` reaches a static method of the object's class, where a class below declares it again.
            if matches!(by, Passed::This) && !private {
                let is_static = method.modifiers.iter().any(Modifier::is_static);

                return is_static && (self.overridden(class, called) || self.uses_static(held, called, seen));
            }

            self.uses_static(held, called, seen)
        })
    }

    /// `assert`, which throws an `AssertionError` that says what it was given, or the text of what it asserts.
    fn asserted(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        arguments: &[&Expression<'_>],
    ) -> Result<Value, Unsupported> {
        let holds = self.truth(body, arguments[0])?;
        let message = match arguments.get(1) {
            Some(told) => self.text_of(body, told)?,
            None => {
                let unit = self.classes[self.text].unit;
                let span = arguments[0].span();
                let text = self
                    .texts
                    .get(unit)
                    .and_then(|text| text.get(span.start.offset as usize..span.end.offset as usize));
                mir::Expression::Text([b"assert(", text.unwrap_or_default(), b")"].concat())
            }
        };
        let line = self.line_of(expression);
        let error = self.error_made(b"AssertionError", line, message)?;
        let failed = mir::Expression::Throw(Box::new(error), Type::Bool);
        let held = mir::Expression::Bool(true);

        Ok((mir::Expression::Conditional(Box::new(holds), Box::new(held), Box::new(failed)), Type::Bool))
    }

    /// An object of PHP's error class of the name, made on the line of this file, which a `catch` of a package takes.
    fn error_made(
        &mut self,
        class: &[u8],
        line: u32,
        message: mir::Expression,
    ) -> Result<mir::Expression, Unsupported> {
        let Some(error) = self.class_named(class) else {
            return Err(self.unsupported("A class that no file declares"));
        };
        self.made.insert(error);
        let made = self.use_class(error)?;
        let site = format!("{line} {}", self.file);
        let maker = self.function_of(error, &[NEW, b" ", site.as_bytes()].concat());
        let arguments = vec![message, mir::Expression::Int(0), mir::Expression::Null(Type::Mixed)];
        let at = mir::Site { file: self.file.to_owned(), line };

        Ok(mir::Expression::At(at, Box::new(mir::Expression::New(made, maker, arguments))))
    }

    /// The method as a function that throws where it runs, for what this program does not compile yet. What makes an
    /// object is no such function, since a program needs the object it asks for.
    fn refused_function(
        &mut self,
        class: usize,
        name: &[u8],
        unsupported: Unsupported,
    ) -> Result<mir::Function, Unsupported> {
        if self.classes[class].name.is_empty() {
            return self.refused_free_function(class, name, unsupported);
        }
        let written = body_of(name);
        if name.starts_with(NEW) || name == BARE {
            return Err(unsupported);
        }
        self.enter((class, class));
        if name.starts_with(set_hook::SET_HOOK) || name.starts_with(set_hook::GET_HOOK) {
            return self.refused_hook(class, name, unsupported);
        }
        let Some(method) = self.find_method(class, written) else {
            return Err(unsupported);
        };
        let (kinds, returns) = self.signature(class, method)?;
        let mut body = Body { returns, ..Body::default() };
        let instance = !method.modifiers.iter().any(Modifier::is_static);
        if instance {
            body.temporary((Type::Object, Some(class)));
        }
        for kind in &kinds {
            body.temporary(*kind);
        }
        let message = [
            unsupported.construct.as_bytes(),
            b" is not compiled yet, in ",
            self.classes[class].full,
            b"::",
            written,
            b".",
        ]
        .concat();
        let line = self.line_refused(&unsupported, method);
        let thrown = self.error_made(b"Error", line, mir::Expression::Text(message))?;
        let parameters = body.locals.len();

        Ok(self.written(class, name, parameters, body, returns, vec![mir::Statement::Throw(thrown)]))
    }

    fn function(&mut self, class: usize, name: &[u8]) -> Result<mir::Function, Unsupported> {
        self.enter((class, class));
        self.scoped = false;
        if self.classes[class].name.is_empty() {
            return if self.script { self.script_function(name) } else { self.free_function(class, name) };
        }
        if name.starts_with(bridged::THROUGH) {
            return self.bridge_function(class, name);
        }
        if name.starts_with(set_hook::SET_HOOK) {
            return self.set_hook_function(class, name);
        }
        if name.starts_with(set_hook::GET_HOOK) {
            return self.get_hook_function(class, name);
        }
        if name.starts_with(classes::FOUND_CASE) || name == classes::SOUGHT_CASE {
            return self.case_of_value(class, name);
        }
        if name == scope::STATICS {
            return self.statics_start(class);
        }
        if name.starts_with(scope::STATIC_PROPERTY) {
            return self.static_property_function(class, name);
        }
        if name.first() == Some(&mir::CONSTANT) {
            return self.constant_function(class, name);
        }
        if name.starts_with(b"$") {
            return if self.script { self.hook_function(class, name) } else { self.hook_by_name(class, name) };
        }
        if let Some(site) = name.strip_prefix(NEW) {
            return self.new_object(class, name, Some(site));
        }
        if name == BARE {
            return self.new_object(class, name, None);
        }
        if name == VALUE_OF_CASE || name == NAME_OF_CASE {
            return self.case_word(class, name);
        }
        if let Some(missing) = self.unloadable(class) {
            return self.never_loaded(class, name, missing);
        }
        let constructor = name.eq_ignore_ascii_case(CONSTRUCTOR);
        let (written_as, suspends) = (name, name.starts_with(YIELDS));
        let name = body_of(name);
        let Some(method) = self.find_method(class, name) else {
            return Err(self.unsupported("A call of a method the class does not declare"));
        };
        let (kinds, returns) = self.signature(class, method)?;
        let by_reference = written_as.starts_with(REFERENCED);
        let returns = if by_reference { Some((Type::Object, None)) } else { returns };
        let text = self.declaring(class, name).map_or(class, |(text, _)| text);
        self.enter((class, text));
        let mut body = Body { returns, by_reference, ..Body::default() };
        let instance = !method.modifiers.iter().any(Modifier::is_static);
        let mut parameters = kinds.len();
        let mut taken = Vec::new();
        if instance {
            parameters += 1;
            let this = body.temporary((Type::Object, Some(class)));
            body.names.insert(b"$this".to_vec(), this);
            body.set.insert(b"$this".to_vec());
        }
        let mut statements = Vec::new();
        if instance {
            statements.push(mir::Statement::Instance);
        }
        for (position, (parameter, kind)) in method.parameter_list.parameters.iter().zip(&kinds).enumerate() {
            let local = self.store(&mut body, parameter, parameter.variable.name, *kind)?;
            Self::referenced_parameter(&mut body, parameter, local);
            taken.push(local);
            self.left_out(&mut body, parameter, local, position, *kind, &mut statements)?;
            if let Some(mask) = self.parameter_check(parameter) {
                let of = self.method_written(class, method);
                let told = told_argument(&of, parameter, position);
                let mut checked = self.check(mask, mir::Expression::Local(local), &told);
                if let mir::Expression::Checked(.., classes) = &mut checked {
                    *classes = self.script_classes(parameter.hint.as_ref())?;
                }
                statements.push(mir::Statement::Set(local, checked));
            }
        }
        // A widened parameter takes a local of its own, after the ones the parameters are passed in.
        for parameter in method.parameter_list.parameters.iter() {
            self.widen(&mut body, parameter.variable.name, &mut statements);
        }
        self.declare_unsettled(&mut body, &mut statements);
        self.declare_named(&mut body, Node::Method(method), &mut statements);
        body.checked = self.check_of(method.return_type_hint.as_ref().map(|hint| &hint.hint)).filter(|_| !by_reference);
        if let Some(hint) = &method.return_type_hint {
            body.told = told_return(&self.method_written(class, method), &hint.hint);
            if body.checked.is_some() {
                body.returned = self.script_classes(Some(&hint.hint))?;
            }
        }
        let yields = generator::yields(Node::Method(method));
        if yields && !self.script && !suspends {
            return self.generator(class, name, method, body, parameters, returns);
        }
        body.suspends = suspends;
        let generator = yields;
        let returns = if generator { Some((Type::Mixed, None)) } else { returns };
        if generator {
            // The type the method declares is the generator's, and its `return` gives what `getReturn` does.
            (body.returns, body.checked) = (returns, None);
        }
        let written = [self.method_written(class, method).as_slice(), b"()"].concat();
        self.enclosing =
            Enclosing { class: self.classes[class].full.to_vec(), bound: instance, written, ..Enclosing::default() };
        let this = instance.then(|| body.this());
        self.take_arguments(&mut body, Node::Method(method), this, taken, &mut statements);
        if constructor {
            self.promote(&mut body, method, &mut statements)?;
        }
        let MethodBody::Concrete(block) = &method.body else {
            return self.refuse(method, "A method with no body");
        };
        if self.script {
            body.named = method.name.value.to_vec();
        }
        self.scoped = !self.script && scope::runs_text(Node::Method(method));
        self.weighed.clear();
        weighed_variables(Node::Method(method), &mut self.weighed);
        self.unsettle_listed(Node::Method(method))?;
        if self.scoped {
            scope::open(&mut body, Node::Method(method), &mut statements);
            reference::declare_statics(&mut body, block.statements.as_slice(), &mut statements);
        }
        if self.script {
            included::declare_assigned(&mut body, block.statements.as_slice());
        }
        if !self.scoped {
            reference::declare_shared(&mut body, block.statements.as_slice(), &mut statements);
            reference::declare_kept(&mut body, &self.kept, &mut statements);
        }
        if !self.scoped {
            let named = block.statements.iter().map(Node::Statement);
            reference::declare_superglobals(&mut body, named, &mut statements);
        }
        let rest = if self.script {
            self.leading_globals(&mut body, block.statements.as_slice(), &mut statements)?
        } else {
            block.statements.iter().collect()
        };
        for statement in rest {
            let before = statements.len();
            self.statement(&mut body, statement, &mut statements)?;
            settle(&mut body, &statements[before..]);
        }
        if generator && !ends(&statements) {
            statements.push(mir::Statement::Return(Some(mir::Expression::Null(Type::Mixed))));
        }
        if body.returns.is_some() && !ends(&statements) {
            let of = self.method_written(class, method);
            statements.push(self.fallen_off(&of, method.return_type_hint.as_ref().map(|hint| &hint.hint)));
        }
        if !body.unset.is_empty() {
            return Err(self.unsupported("A property the constructor may leave unset"));
        }

        Ok(self.written(class, written_as, parameters, body, returns, statements))
    }

    fn written(
        &self,
        class: usize,
        name: &[u8],
        parameters: usize,
        body: Body,
        returns: Option<Kind>,
        statements: Vec<mir::Statement>,
    ) -> mir::Function {
        let mut full = self.classes[class].full.to_vec();
        full.extend_from_slice(b"::");
        full.extend_from_slice(name);

        mir::Function {
            yields: None,
            asynchronous: false,
            name: full,
            parameters,
            locals: body.locals,
            returns: returns.map(|kind| kind.0),
            body: statements,
        }
    }

    /// What `new` runs: each property's default, then the constructor the class has or inherits. A thrown class has
    /// one for each place that writes `new`, whose `site` gives the line and the file PHP sets before the constructor.
    /// With no `site`, no constructor runs.
    fn new_object(&mut self, class: usize, name: &[u8], site: Option<&[u8]>) -> Result<mir::Function, Unsupported> {
        let id = self.use_class(class)?;
        let constructor = self.method_of(class, CONSTRUCTOR);
        // Only a `new` runs the constructor, so what makes a bare object takes none of its arguments.
        let kinds = match constructor.filter(|_| site.is_some()) {
            Some((held, method)) => self.signature(held, method)?.0,
            None => Vec::new(),
        };
        let mut body = Body::default();
        let this = body.temporary((Type::Object, Some(class)));
        let arguments: Vec<_> = std::iter::once(this)
            .chain(kinds.iter().map(|kind| body.temporary(*kind)))
            .map(mir::Expression::Local)
            .collect();
        let mut statements = Vec::new();
        for index in 0..self.used[id.0].properties.len() {
            let property = Rc::clone(&self.used[id.0].properties[index]);
            if self.celled(&property) {
                // A property that holds a shared value starts with one, which its default or null is in.
                let value = match property.default {
                    Some(default) => {
                        let outer = self.enter((self.class, property.text));
                        let value = self.standing(default, property.kind);
                        self.enter(outer);
                        self.stored(&property, value?)
                    }
                    None => {
                        let nothing = vec![mir::Expression::Null(Type::Mixed)];
                        mir::Expression::Runtime("sharp_shared_new", Type::Object, nothing)
                    }
                };
                let object = Box::new(mir::Expression::Local(this));
                statements.push(mir::Statement::Evaluate(mir::Expression::SetField(
                    object,
                    id,
                    index,
                    Box::new(value),
                )));
                continue;
            }
            let Some(default) = property.default else {
                if self.holds_unwritten(&property) {
                    let object = Box::new(mir::Expression::Local(this));
                    let nothing = Box::new(unset::unwritten());
                    statements.push(mir::Statement::Evaluate(mir::Expression::SetField(object, id, index, nothing)));
                }
                if site.is_none() || property.starts_null() || self.may_be_unset(&property) {
                    continue;
                }
                // The constructor that runs checks the ones its own class declares.
                let held = constructor.map(|(held, _)| self.use_class(held)).transpose()?;
                if !self.starts_null(&property) && held.is_none_or(|held| index >= self.used[held.0].properties.len()) {
                    return Err(self.unsupported("A property the constructor may leave unset"));
                }
                continue;
            };
            let outer = self.enter((self.class, property.text));
            let value = self.standing(default, property.kind);
            self.enter(outer);
            let value = match value {
                Ok(value) => value,
                // A property that starts as what a class no file declares holds starts as nothing, where a program of
                // PHP# calls the package.
                Err(_) if self.stubs => continue,
                Err(unsupported) => return Err(unsupported),
            };
            let value = self.checked(property.check, value, UNTOLD);
            let value = Box::new(self.stored(&property, value));
            let object = Box::new(mir::Expression::Local(this));
            statements.push(mir::Statement::Evaluate(mir::Expression::SetField(object, id, index, value)));
        }
        let mut words = site.unwrap_or_default().splitn(3, |byte| *byte == b' ').skip(1);
        if let (Some(line), Some(file)) = (words.next(), words.next()) {
            let line = std::str::from_utf8(line).ok().and_then(|line| line.parse().ok()).unwrap_or(0);
            let set = [
                (b"file".as_slice(), mir::Expression::Text(file.to_vec())),
                (b"line".as_slice(), mir::Expression::Int(line)),
                // PHP's own classes declare it, and keep the calls `new` is made in.
                (b"trace".as_slice(), mir::Expression::Runtime("sharp_trace", Type::Array, Vec::new())),
            ];
            for (property, value) in set {
                let Some(index) = self.used[id.0].properties.iter().position(|held| held.name == property) else {
                    continue;
                };
                let object = Box::new(mir::Expression::Local(this));
                let value = mir::Expression::SetField(object, id, index, Box::new(value));
                statements.push(mir::Statement::Evaluate(value));
            }
        }
        // One made by a call of its class's name keeps the calls it is made in too, and takes its place as it is thrown.
        if site.is_some_and(|site| !site.contains(&b' '))
            && let Some(index) = self.used[id.0].properties.iter().position(|held| held.name == b"trace")
            && self.thrown_class(class)
        {
            let calls = mir::Expression::Runtime("sharp_trace", Type::Array, Vec::new());
            let object = Box::new(mir::Expression::Local(this));
            let value = mir::Expression::SetField(object, id, index, Box::new(calls));
            statements.push(mir::Statement::Evaluate(value));
        }
        if let Some((held, _)) = constructor.filter(|_| site.is_some()) {
            let call = mir::Expression::Call(self.function_bound(held, CONSTRUCTOR, class), arguments);
            statements.push(mir::Statement::Evaluate(call));
        }
        // The header's message is what the program prints for an exception nothing catches.
        if self.thrown_class(class) {
            let index = self.used[id.0].properties.iter().position(|property| property.name == b"message");
            if let Some(index) = index {
                let object = Box::new(mir::Expression::Local(this));
                let message = Box::new(mir::Expression::Field(object, id, index));
                let message = mir::Expression::Cast(Type::Text, message);
                statements.push(mir::Statement::Message(mir::Expression::Local(this), message));
            }
        }

        // Only an object whose constructor returned runs its `__destruct`, as PHP has it.
        if self.method_of(class, DESTRUCTOR).is_some() {
            self.named.insert(DESTRUCTOR.to_vec());
            let object = vec![mir::Expression::Local(this)];
            let armed = mir::Expression::Runtime("sharp_arm", Type::Mixed, object);
            statements.push(mir::Statement::Evaluate(armed));
        }

        Ok(self.written(class, name, kinds.len() + 1, body, None, statements))
    }

    /// What a constructor does before its body: it sets each promoted parameter's property.
    fn promote(
        &mut self,
        body: &mut Body,
        method: &Method<'_>,
        statements: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        let id = self.use_class(self.class)?;
        for index in 0..self.used[id.0].properties.len() {
            let property = Rc::clone(&self.used[id.0].properties[index]);
            let promoted = method.parameter_list.parameters.iter().find(|parameter| {
                property.declared_by == self.classes[self.class].full
                    && parameter.modifiers.iter().next().is_some()
                    && parameter.variable.name.strip_prefix(b"$") == Some(property.name)
            });
            match promoted.and_then(|parameter| body.names.get(parameter.variable.name)) {
                Some(local) => {
                    let object = Box::new(mir::Expression::Local(mir::Local(0)));
                    let value = Box::new(self.stored(&property, mir::Expression::Local(*local)));
                    let set = mir::Expression::SetField(object, id, index, value);
                    statements.push(mir::Statement::Evaluate(set));
                }
                None if property.default.is_none()
                    && !property.starts_null()
                    && !self.may_be_unset(&property)
                    && !self.celled(&property)
                    && !self.starts_null(&property) =>
                {
                    body.unset.insert(index);
                }
                None => {}
            }
        }

        Ok(())
    }

    /// The local of the variable, which a value of the type is written to.
    /// Whether the body being written is a script's own, not a method's of a class it declares.
    fn dynamic(&self) -> bool {
        self.scoped || (self.script && self.classes[self.class].name.is_empty())
    }

    /// Whether the body being written is a script's own, whose variables may be unset while it runs.
    fn interpreted(&self) -> bool {
        self.script && self.classes[self.class].name.is_empty()
    }

    fn store(
        &mut self,
        body: &mut Body,
        node: &impl HasSpan,
        name: &[u8],
        kind: Kind,
    ) -> Result<mir::Local, Unsupported> {
        body.set.insert(name.to_vec());
        if body.shared.contains_key(name) {
            return self.refuse(node, "A write of this form to a variable held by reference");
        }
        if let Some(local) = body.names.get(name) {
            if body.locals.get(local.0) != Some(&kind.0) || body.classes.get(local.0) != Some(&kind.1) {
                self.widened.insert(name.to_vec());
                return self.refuse(node, assign::CHANGES);
            }

            return Ok(*local);
        }
        let local = body.temporary(kind);
        body.names.insert(name.to_vec(), local);

        Ok(local)
    }

    fn statements(
        &mut self,
        body: &mut Body,
        statements: &[Statement<'_>],
    ) -> Result<Vec<mir::Statement>, Unsupported> {
        let mut written = Vec::new();
        for statement in statements {
            let before = written.len();
            // What a loop, a `switch` or a `try` sets may not run.
            let unset = may_not_run(statement).then(|| body.unset.clone());
            self.statement(body, statement, &mut written)?;
            match unset {
                Some(unset) => body.unset = unset,
                None => settle(body, &written[before..]),
            }
        }

        Ok(written)
    }

    /// `unset` of an entry of an array, or of an object that answers `[...]`.
    fn entry_unset(
        &mut self,
        body: &mut Body,
        value: &Expression<'_>,
        written: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        if let Some(unset) = self.nested_unset(body, value)? {
            written.push(unset);
            return Ok(());
        }
        let Expression::ArrayAccess(access) = value else {
            return self.refuse(value, "`unset` of more than a variable or its entry");
        };
        let place = if is_this(access.array) || (self.asks_entries() && self.gives_object(body, access.array)?) {
            // The object answers the `unset` itself, so a local of its own stands for its place.
            let object = self.value_of(body, access.array, Type::Mixed)?;
            let local = body.temporary((Type::Mixed, None));
            written.push(mir::Statement::Set(local, object));
            mir::Place::Local(local)
        } else {
            self.array_place(body, access.array)?
        };
        let key = self.value_of(body, access.index, Type::Mixed)?;
        written.push(self.entry_removed(body, place, key));

        Ok(())
    }

    /// `unset` of the entry of the key in what the place holds. A place of an `array` holds no value of any type, so it
    /// is removed from as the array it is.
    fn entry_removed(&mut self, body: &Body, place: mir::Place, key: mir::Expression) -> mir::Statement {
        let held = match &place {
            mir::Place::Local(local) => body.locals.get(local.0).copied(),
            mir::Place::Field(_, class, index) => Some(self.used[class.0].properties[*index].kind.0),
            _ => None,
        };
        let symbol = if held == Some(Type::Array) {
            "sharp_array_unset"
        } else {
            self.offsets(&[b"offsetunset"]);
            "sharp_offset_unset"
        };

        mir::Statement::Evaluate(mir::Expression::Mutate(symbol, Box::new(place), vec![key], None))
    }

    /// `$text[$at] = $byte`, which gives the variable another `string`. None where the variable holds no `string`.
    fn text_written(
        &mut self,
        body: &mut Body,
        target: &Expression<'_>,
        value: &Expression<'_>,
    ) -> Result<Option<mir::Statement>, Unsupported> {
        let Expression::ArrayAccess(access) = target else {
            return Ok(None);
        };
        let Expression::Variable(Variable::Direct(variable)) = access.array else {
            return Ok(None);
        };
        let held = body.names.get(variable.name).copied().filter(|_| body.set.contains(variable.name));
        let Some(local) = held.filter(|local| !self.dynamic() && body.locals.get(local.0) == Some(&Type::Text)) else {
            return Ok(None);
        };
        let at = self.value_of(body, access.index, Type::Int)?;
        let byte = self.text_of(body, value)?;
        let given = vec![mir::Expression::Local(local), at, byte];
        let text = mir::Expression::Runtime("sharp_text_set_offset", Type::Text, given);

        Ok(Some(mir::Statement::Set(local, text)))
    }

    /// The record of an example's claim, when `expression` is a call of the recording class's `value`.
    fn record(&mut self, body: &mut Body, expression: &Expression<'_>) -> Result<Option<mir::Statement>, Unsupported> {
        let Expression::Call(Call::StaticMethod(call)) = expression else {
            return Ok(None);
        };
        let (Some(records), Expression::Identifier(class), ClassLikeMemberSelector::Identifier(method)) =
            (self.outside.records.clone(), call.class, &call.method)
        else {
            return Ok(None);
        };
        let named = self.name_written(class).map(|name| name.strip_prefix(b"\\").unwrap_or(name).to_ascii_lowercase());
        if method.value != b"value" || named.as_deref() != Some(records.as_slice()) {
            return Ok(None);
        }
        let mut arguments = call.argument_list.arguments.iter();
        let (Some(Argument::Positional(line)), Some(Argument::Positional(value)), None) =
            (arguments.next(), arguments.next(), arguments.next())
        else {
            return self.refuse(expression, "A record of other than a line and a value").map(Some);
        };
        let line = self.value_of(body, line.value, Type::Int)?;
        let value = self.value_of(body, value.value, Type::Mixed)?;

        Ok(Some(mir::Statement::Record { line, value, shape: b"a".to_vec() }))
    }

    fn statement_written(
        &mut self,
        body: &mut Body,
        statement: &Statement<'_>,
        written: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        written.push(mir::Statement::Line(mir::Site { file: self.file.to_owned(), line: self.line_of(statement) }));
        match statement {
            Statement::Static(declared) => self.declare_static(body, declared, written)?,
            Statement::Block(block) => written.append(&mut self.statements(body, block.statements.as_slice())?),
            Statement::Noop(_) => {}
            Statement::Class(node) if self.script => written.extend(self.declare_now(node)),
            Statement::Interface(_) | Statement::Trait(_) | Statement::Enum(_) if self.script => {}
            Statement::Function(node) if self.script => written.extend(self.declare_function_now(node)),
            Statement::Constant(constant) => written.extend(self.declared_constants(body, constant)?),
            Statement::Unset(unset) if unset.values.iter().all(|value| self.loose_property(body, value)) => {
                for value in unset.values.iter() {
                    written.extend(self.loose_unset(body, value)?);
                }
            }
            Statement::Unset(unset) if let Some(unset) = self.field_unsets(body, unset.values.as_slice())? => {
                written.extend(unset);
            }
            Statement::Unset(unset)
                if !self.script
                    && unset.values.iter().all(|value| matches!(value, Expression::Variable(Variable::Direct(_)))) =>
            {
                for value in unset.values.iter() {
                    written.push(self.variable_unset(body, value)?);
                }
            }
            Statement::Unset(unset) if self.interpreted() => {
                for value in unset.values.iter() {
                    written.push(self.script_unset(body, value)?);
                }
            }
            Statement::Unset(unset) if unset.values.iter().all(|value| matches!(value, Expression::ArrayAccess(_))) => {
                for value in unset.values.iter() {
                    match reference::part_of_shared(body, value) {
                        Some(name) => self.with_shared(body, name, false, written, |front, body, written| {
                            front.entry_unset(body, value, written)
                        })?,
                        None => match self.unset_in_celled_part(value) {
                            Some(property) => {
                                let node = Node::Expression(value);
                                let calls = reference::calls(node);
                                self.with_celled(body, property, node, calls, written, |front, body, written| {
                                    front.entry_unset(body, value, written)
                                })?;
                            }
                            None => self.entry_unset(body, value, written)?,
                        },
                    }
                }
            }
            Statement::Expression(statement) => match statement.expression {
                Expression::Throw(throw) => written.push(self.throw(body, throw.exception)?),
                Expression::UnaryPrefix(unary) if matches!(unary.operator, UnaryPrefixOperator::ErrorControl(_)) => {
                    let silenced = self.effect(body, unary.operand)?;
                    written.extend(Self::silenced(body, silenced));
                }
                expression if let Some(name) = reference::written_in_part(body, expression) => {
                    self.write_shared_part(body, name, expression, written)?;
                }
                expression if let Some(property) = self.written_in_celled_part(expression) => {
                    self.write_celled_part(body, property, expression, written)?;
                }
                expression if let Some(property) = self.written_in_loose_part(body, expression) => {
                    self.write_loose_part(body, property, expression, written)?;
                }
                expression if let Some(record) = self.record(body, expression)? => written.push(record),
                expression => written.push(self.written_effect(body, expression)?),
            },
            Statement::Try(attempt) => written.push(self.attempt(body, attempt)?),
            Statement::Return(r#return)
                if let Some(property) = r#return.value.and_then(|value| self.written_in_celled_part(value))
                    && !body.held.contains_key(&assign::place_of(property)) =>
            {
                self.return_celled_part(body, property, statement, written)?;
            }
            Statement::Return(r#return) if body.by_reference => {
                if !body.unset.is_empty() {
                    return self.refuse(statement, "A `return` before every property is set");
                }
                let value = match r#return.value {
                    Some(Expression::Variable(Variable::Direct(one))) if body.shared.contains_key(one.name) => {
                        body.set.insert(one.name.to_vec());
                        mir::Expression::Local(body.shared[one.name])
                    }
                    Some(Expression::Access(held @ Access::Property(_))) => {
                        let (object, class, index, field) = self.property(body, held)?;
                        if !self.celled(&field) {
                            return self.refuse(statement, "A `return` by reference of a property no reference holds");
                        }

                        mir::Expression::Field(Box::new(object), class, index)
                    }
                    _ => {
                        return self
                            .refuse(statement, "A `return` by reference of what is no variable held by reference");
                    }
                };
                written.push(mir::Statement::Return(Some(value)));
            }
            Statement::Return(r#return) => {
                if !body.unset.is_empty() {
                    return self.refuse(statement, "A `return` before every property is set");
                }
                let value = match (r#return.value, body.returns) {
                    (Some(value), Some(kind)) => {
                        let told = body.told.clone();
                        let value = self.value_as(body, value, kind, &told)?;
                        let mut value = self.checked(body.checked, value, &told);
                        if let mir::Expression::Checked(.., classes) = &mut value {
                            classes.clone_from(&body.returned);
                        }
                        Some(value)
                    }
                    (None, None) => None,
                    (None, Some((Type::Mixed, _))) => Some(mir::Expression::Null(Type::Mixed)),
                    _ => return self.refuse(statement, "This `return`"),
                };
                written.push(mir::Statement::Return(value));
            }
            Statement::If(r#if) => {
                let IfBody::Statement(branches) = &r#if.body else {
                    return self.refuse(statement, "This `if`");
                };
                let condition = self.truth(body, r#if.condition)?;
                let before = body.set.clone();
                let unset = body.unset.clone();
                let then = self.statements(body, std::slice::from_ref(branches.statement))?;
                // What a branch that goes on leaves unset is unset after the `if`.
                let mut left = if ends(&then) { HashSet::default() } else { body.unset.clone() };
                let mut after = std::mem::replace(&mut body.set, before.clone());
                let mut chain = Vec::new();
                for clause in branches.else_if_clauses.iter() {
                    body.set = before.clone();
                    let condition = self.truth(body, clause.condition)?;
                    body.unset.clone_from(&unset);
                    let then = self.statements(body, std::slice::from_ref(clause.statement))?;
                    if !ends(&then) {
                        left.extend(body.unset.iter().copied());
                    }
                    after.retain(|name| body.set.contains(name));
                    chain.push((condition, then));
                }
                body.set = before;
                body.unset = unset;
                let mut otherwise = match &branches.else_clause {
                    Some(clause) => self.statements(body, std::slice::from_ref(clause.statement))?,
                    None => Vec::new(),
                };
                if !ends(&otherwise) {
                    left.extend(body.unset.iter().copied());
                }
                body.unset = left;
                after.retain(|name| body.set.contains(name));
                body.set = after;
                for (condition, then) in chain.into_iter().rev() {
                    otherwise = vec![mir::Statement::If { condition, then, otherwise }];
                }
                written.push(mir::Statement::If { condition, then, otherwise });
            }
            Statement::While(r#while) => {
                let condition = self.truth(body, r#while.condition)?;
                let before = body.set.clone();
                let turn = self.statements(body, r#while.body.statements())?;
                body.set = before;
                written.push(mir::Statement::Loop { condition, body: turn, step: Vec::new(), test_first: true });
            }
            Statement::DoWhile(r#do) => {
                let turn = self.statements(body, std::slice::from_ref(r#do.statement))?;
                let condition = self.truth(body, r#do.condition)?;
                written.push(mir::Statement::Loop { condition, body: turn, step: Vec::new(), test_first: false });
            }
            Statement::For(r#for) => {
                for initialization in r#for.initializations.iter() {
                    written.push(self.effect(body, initialization)?);
                }
                let mut conditions = r#for.conditions.iter();
                let condition = match (conditions.next(), conditions.next()) {
                    (None, _) => mir::Expression::Bool(true),
                    (Some(condition), None) => self.truth(body, condition)?,
                    _ => return self.refuse(statement, "A `for` with several conditions"),
                };
                let before = body.set.clone();
                let turn = self.statements(body, r#for.body.statements())?;
                let mut step = Vec::new();
                let conditions = r#for.conditions.iter().next();
                for increment in r#for.increments.iter() {
                    self.bounded = conditions.is_some_and(|condition| bounds(condition, increment));
                    let written = self.effect(body, increment);
                    self.bounded = false;
                    step.push(written?);
                }
                body.set = before;
                written.push(mir::Statement::Loop { condition, body: turn, step, test_first: true });
            }
            Statement::Foreach(each) => self.each(body, each, written)?,
            Statement::Switch(switch) => self.switched(body, switch, written)?,
            // Only the interpreter runs a script, so only it calls `sharp_echo`.
            Statement::Echo(echo) => self.echo(body, echo.values.iter(), written)?,
            Statement::EchoTag(echo) if self.script => self.echo(body, echo.values.iter(), written)?,
            Statement::OpeningTag(_) | Statement::ClosingTag(_) if self.script => {}
            Statement::Inline(inline) if self.script => {
                let mut text = inline.value;
                // Text past the file's start follows a `?>`, which takes the newline after it.
                if inline.span.start.offset > 0 {
                    text = text.strip_prefix(b"\r\n").or_else(|| text.strip_prefix(b"\n")).unwrap_or(text);
                }
                written.push(echoed(mir::Expression::Text(text.to_vec())));
            }
            Statement::Break(out) => written.push(mir::Statement::Break(self.loops_out(statement, out.level)?)),
            Statement::Continue(on) => written.push(mir::Statement::Continue(self.loops_out(statement, on.level)?)),
            Statement::Goto(goto) => {
                if !body.unset.is_empty() {
                    return self.refuse(statement, "A `goto` before every property is set");
                }
                let name = goto.label.value.to_vec();
                if !self.dynamic() && !body.goes_to(&name) {
                    return self.refuse(statement, "A `goto` back past where a variable may not be set");
                }
                written.push(mir::Statement::Goto(name));
            }
            Statement::Label(label) => {
                body.reaches(label.name.value);
                written.push(mir::Statement::Label(label.name.value.to_vec()));
            }
            // The body's start already holds it.
            Statement::Global(global)
                if global.variables.iter().all(
                    |variable| matches!(variable, Variable::Direct(variable) if body.globals.contains(variable.name)),
                ) => {}
            _ => return self.refuse(statement, "This statement"),
        }

        if matches!(statement, Statement::Expression(_)) {
            self.rekeep(body, Node::Statement(statement), written);
        }

        Ok(())
    }

    /// Whether objects of the class are thrown.
    fn thrown_class(&self, declared: usize) -> bool {
        self.class_named(b"Throwable").is_some_and(|throwable| self.closure(declared).contains(&throwable))
    }

    /// The line of the file being written that the node starts on.
    fn line_of(&self, node: &impl HasSpan) -> u32 {
        self.line_at(node.span().start.offset)
    }

    fn line_at(&self, offset: u32) -> u32 {
        let ends = self.classes.get(self.text).and_then(|class| self.newlines.get(class.unit));
        let line = ends.map_or(0, |ends| ends.partition_point(|end| *end < offset as usize)) + 1;

        u32::try_from(line).unwrap_or(0)
    }

    /// The line of what is not compiled yet, or of the function it is in where another file holds it.
    fn line_refused(&self, unsupported: &Unsupported, function: &impl HasSpan) -> u32 {
        if unsupported.offset > 0 && unsupported.file == self.file {
            self.line_at(unsupported.offset)
        } else {
            self.line_of(function)
        }
    }

    fn throw(&mut self, body: &mut Body, expression: &Expression<'_>) -> Result<mir::Statement, Unsupported> {
        // A text's exception may be of a class only the program knows, so what it throws is checked while it runs.
        if self.script {
            return Ok(mir::Statement::Throw(self.value_of(body, expression, Type::Mixed)?));
        }
        let mut value = self.value_of(body, expression, Type::Object)?;
        match self.class_of(body, &value) {
            Some(class) if self.thrown_class(class) => {}
            // An object whose class the code does not tell is checked as it is thrown.
            None if let Some(throwable) = self.class_named(b"Throwable") => {
                let told = b"Cannot throw objects that do not implement Throwable";
                value = self.instance(throwable, mir::Expression::Boxed(Type::Object, Box::new(value)), told)?;
            }
            _ => return self.refuse(expression, "A `throw` of an object of no known exception class"),
        }
        if !matches!(expression, Expression::Instantiation(_)) {
            return Ok(mir::Statement::Throw(value));
        }
        let site = mir::Site { file: self.file.to_owned(), line: self.line_of(expression) };

        Ok(mir::Statement::Throw(mir::Expression::At(site, Box::new(value))))
    }

    fn attempt(&mut self, body: &mut Body, attempt: &Try<'_>) -> Result<mir::Statement, Unsupported> {
        if self.script {
            return self.script_attempt(body, attempt);
        }
        let before = body.set.clone();
        let tried = self.statements(body, attempt.block.statements.as_slice())?;
        // What every way out that goes on has set.
        let mut after = (!ends(&tried)).then(|| body.set.clone());
        let mut catches = Vec::new();
        for clause in attempt.catch_clauses.iter() {
            body.set.clone_from(&before);
            let mut named = Vec::new();
            self.caught(&clause.hint, &mut named)?;
            let mut types = Vec::new();
            for class in &named {
                types.extend(self.tags(*class)?);
            }
            // No tags would take every exception.
            if named.is_empty() {
                types.push(u64::MAX);
            }
            if named.iter().any(|class| self.classes[*class].full == b"Throwable") {
                types.clear();
            }
            let throwable = self.class_named(b"Throwable");
            let is_thrown = |class: usize| {
                !self.is_interface(class) || throwable.is_some_and(|throwable| self.closure(class).contains(&throwable))
            };
            let class = match named.as_slice() {
                [class] if is_thrown(*class) => Some(*class),
                _ => throwable,
            };
            if clause.variable.as_ref().is_some_and(|variable| body.shared.contains_key(variable.name)) {
                return self.refuse(clause, "An exception caught into a variable held by reference");
            }
            let local = clause.variable.as_ref().map(|variable| {
                let local = body.temporary((Type::Object, class));
                // A method that runs text holds the variable in its scope's local, which takes the exception.
                let mut held = body.scope.and_then(|_| body.names.get(variable.name).copied());
                // A variable the function gives another type is held by a local of any type, which takes the exception.
                if held.is_none() && self.widened.contains(variable.name) {
                    let any = body.temporary((Type::Mixed, None));
                    body.names.insert(variable.name.to_vec(), any);
                    held = Some(any);
                }
                if held.is_none() {
                    body.names.insert(variable.name.to_vec(), local);
                }
                body.set.insert(variable.name.to_vec());
                (local, held)
            });
            let mut taken = self.statements(body, clause.block.statements.as_slice())?;
            if let Some((local, Some(held))) = local {
                let caught = boxed(Type::Object, mir::Expression::Local(local));
                taken.insert(0, mir::Statement::Set(held, caught));
            }
            let local = local.map(|(local, _)| local);
            if !ends(&taken) {
                match &mut after {
                    Some(after) => after.retain(|name| body.set.contains(name)),
                    None => after = Some(body.set.clone()),
                }
            }
            catches.push(mir::Catch { types, plain: Vec::new(), local, body: taken });
        }
        body.set = after.unwrap_or_else(|| before.clone());
        let finally = match &attempt.finally_clause {
            Some(clause) => self.statements(body, clause.block.statements.as_slice())?,
            None => Vec::new(),
        };

        Ok(mir::Statement::Try { body: tried, catches, finally })
    }

    /// The classes a `catch` names.
    fn caught(&self, hint: &Hint<'_>, named: &mut Vec<usize>) -> Result<(), Unsupported> {
        match hint {
            Hint::Parenthesized(inner) => self.caught(inner.hint, named),
            Hint::Union(union) => {
                self.caught(union.left, named)?;
                self.caught(union.right, named)
            }
            Hint::Identifier(name) => match self.class_at(name) {
                Some(class) => {
                    named.push(class);
                    Ok(())
                }
                // No exception is of a class no file declares.
                None => Ok(()),
            },
            _ => self.refuse(hint, "A `catch` of this type"),
        }
    }

    /// The tags of the exceptions a `catch` of the class takes: its own and every subtype's.
    fn tags(&mut self, caught: usize) -> Result<Vec<u64>, Unsupported> {
        let mut tags = Vec::new();
        for declared in 0..self.classes.len() {
            if self.classes[declared].is_class() && self.closure(declared).contains(&caught) {
                let id = self.use_class(declared)?;
                tags.push(mir::Exception::tag_of(id));
            }
        }
        // The runtime throws its own exception for a division by zero.
        if matches!(self.classes[caught].full, b"DivisionByZeroError" | b"ArithmeticError" | b"Error") {
            tags.push(mir::Exception::DivideByZero.tag());
        }
        // No tags would take every exception, so a type nothing is takes one no object has.
        if tags.is_empty() {
            tags.push(u64::MAX);
        }

        Ok(tags)
    }

    fn echo<'argument>(
        &mut self,
        body: &mut Body,
        values: impl Iterator<Item = &'argument &'argument Expression<'argument>>,
        written: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        for value in values {
            let text = self.text_of(body, value)?;
            written.push(echoed(text));
        }

        Ok(())
    }

    /// A `foreach` over an array, which a local holds as it was when the loop began.
    fn each(
        &mut self,
        body: &mut Body,
        each: &Foreach<'_>,
        written: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        // A value of any type of compiled PHP is walked where it is, so the loop sees what an object gains. A text's
        // subject may be a generator or an object, which the interpreter walks itself.
        let mut loose = !self.script && self.loose(body, each.expression);
        let (key, value) = match &each.target {
            ForeachTarget::Value(target) => (None, target.value),
            ForeachTarget::KeyValue(target) => (Some(target.key), target.value),
        };
        let referenced = reference::referenced_value(value);
        // PHP finds the array of a loop by reference once, however its keys change while it runs.
        let found = match each.expression {
            Expression::ArrayAccess(_) if referenced.is_some() => self.hold_indexes(body, each.expression, written)?,
            _ => Vec::new(),
        };
        let array = if self.script {
            self.iterable(body, each.expression)?
        } else if loose {
            self.value_of(body, each.expression, Type::Mixed)?
        } else {
            match self.value(body, each.expression)? {
                // An object is walked by what it is, wherever the loop's head gets it from.
                (object, Type::Object) if self.iterated(body, &object) || self.class_of(body, &object).is_some() => {
                    loose = true;
                    boxed(Type::Object, object)
                }
                // A value of any type, such as what a method with `yield` gives, is walked as what it then is.
                (made, Type::Mixed) => {
                    loose = true;
                    made
                }
                value => self.coerced(each.expression, value, Type::Array, UNTOLD)?,
            }
        };
        let kind = if self.script || loose { Type::Mixed } else { Type::Array };
        let array = if loose && self.asks_entries() { self.iterator_of(array) } else { array };
        let held = body.temporary((kind, None));
        written.push(mir::Statement::Set(held, array));
        let site = loose.then(|| (self.file.as_bytes().to_vec(), self.line_of(each.expression)));
        let before = body.set.clone();
        let mut first = Vec::new();
        // PHP writes the value's target before the key's.
        let (value, bound) = match referenced {
            Some(name) => (body.temporary((Type::Mixed, None)), Some(name)),
            None => (self.element(body, value, &mut first)?, None),
        };
        let mut key = key.map(|key| self.element(body, key, &mut first)).transpose()?;
        if let Some(name) = bound {
            let read = *key.get_or_insert_with(|| body.temporary((Type::Mixed, None)));
            // The loop's variable that is also its array walks the array it started with, which nothing else names.
            let own = matches!(each.expression, Expression::Variable(Variable::Direct(array)) if array.name == name);
            // So does what a call gives.
            let own = own || matches!(each.expression, Expression::Call(_) | Expression::Array(_)) && !self.script;
            let entry = if own {
                self.bound_own_entry(body, each, name, (held, read))?
            } else {
                self.bound_entry(body, each, name, read)?
            };
            first.splice(0..0, entry);
        }
        for place in found {
            body.held.remove(&place);
        }
        let turn = [first, self.statements(body, each.body.statements())?].concat();
        body.set = before;
        written.push(mir::Statement::ForEach { array: held, site, key, value, body: turn });
        if self.script {
            // A generator the loop walked goes with the loop, which runs its `finally`.
            written.push(mir::Statement::Set(held, mir::Expression::Null(Type::Mixed)));
        }

        Ok(())
    }

    /// The object an expression reads a member of, and its class. `$this` itself is read before every property is set.
    fn object(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
    ) -> Result<(mir::Expression, usize), Unsupported> {
        let value = if is_this(expression) && body.names.contains_key(b"$this".as_slice()) {
            mir::Expression::Local(body.this())
        } else {
            self.value_of(body, expression, Type::Object)?
        };
        match self.class_of(body, &value) {
            Some(class) => Ok((value, class)),
            None => self.refuse(expression, "An object of no known class"),
        }
    }

    /// The value a method is called on: an object with its class, or a value of any type where its class is unknown.
    /// Whether the expression is a `$this` in code that runs with no object.
    fn has_no_this(&self, body: &Body, expression: &Expression<'_>) -> bool {
        !self.script && is_this(expression) && !body.names.contains_key(b"$this".as_slice())
    }

    fn receiver(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
    ) -> Result<(mir::Expression, Option<usize>), Unsupported> {
        if is_this(expression) && body.names.contains_key(b"$this".as_slice()) {
            return Ok((mir::Expression::Local(body.this()), Some(self.class)));
        }

        match self.value(body, expression)? {
            (value, Type::Object) => match self.class_of(body, &value) {
                Some(class) => Ok((value, Some(class))),
                None => Ok((boxed(Type::Object, value), None)),
            },
            (value, Type::Mixed) => Ok((value, None)),
            _ => self.refuse(expression, "A method of a value that is no object"),
        }
    }

    /// A call of a method on a value of no known class, which gives a value of any type.
    fn named(
        &mut self,
        body: &mut Body,
        object: mir::Expression,
        selector: &ClassLikeMemberSelector<'_>,
        list: &ArgumentList<'_>,
    ) -> Result<(mir::Expression, Option<Kind>), Unsupported> {
        if parameters::ordered_by_name(list.arguments.as_slice()) {
            let name = match selector {
                ClassLikeMemberSelector::Identifier(name) => {
                    self.named.insert(name.value.to_ascii_lowercase());
                    mir::Expression::Text(name.value.to_vec())
                }
                ClassLikeMemberSelector::Variable(held) => {
                    self.computed = true;
                    self.value_of(body, &Expression::Variable(held.clone()), Type::Text)?
                }
                ClassLikeMemberSelector::Expression(braced) => {
                    self.computed = true;
                    self.value_of(body, braced.expression, Type::Text)?
                }
                _ => return self.refuse(selector, "A call of a computed method"),
            };
            let pair = [object, boxed(Type::Text, name)].map(mir::Item::Next);
            let pair = boxed(Type::Array, mir::Expression::ArrayOf(pair.into()));
            let called = self.spread_call(body, pair, list.arguments.as_slice())?;

            return Ok((called, Some((Type::Mixed, None))));
        }
        let arguments = self.arguments(list.arguments.as_slice())?;
        if !self.script
            && let ClassLikeMemberSelector::Identifier(name) = selector
            && name.value.eq_ignore_ascii_case(b"getOffset")
            && let [date, local, raw @ Expression::Variable(_), saving @ Expression::Variable(_)] = arguments[..]
        {
            return self.zone_offsets(body, object, [date, local, raw, saving]);
        }
        let runs = |argument: &&Expression<'_>| !matches!(argument, Expression::Literal(_) | Expression::Variable(_));
        let object = match selector {
            // What is no object stops the call before an argument that runs code does.
            ClassLikeMemberSelector::Identifier(name) if !self.script && arguments.iter().any(runs) => {
                self.raises = true;
                let checked = vec![mir::Expression::Text(name.value.to_vec()), object];
                mir::Expression::Runtime("sharp_method_target", Type::Mixed, checked)
            }
            _ => object,
        };
        let mut passed = vec![object];
        for argument in arguments {
            passed.push(self.value_of(body, argument, Type::Mixed)?);
        }
        Ok((self.called_on(body, selector, passed)?, Some((Type::Mixed, None))))
    }

    /// `$zone->getOffset($date, $local, $rawOffset, $dstOffset)`, which an `IntlTimeZone` writes its offsets into the
    /// last two of. A call by name passes each value as it is, so the runtime gives back what the two hold after it.
    fn zone_offsets(
        &mut self,
        body: &mut Body,
        object: mir::Expression,
        [date, local, raw, saving]: [&Expression<'_>; 4],
    ) -> Result<(mir::Expression, Option<Kind>), Unsupported> {
        self.named.insert(b"getoffset".to_vec());
        self.raises = true;
        let mut before = Vec::new();
        let mut held = Vec::new();
        let target = body.temporary((Type::Mixed, None));
        before.push(mir::Statement::Set(target, object));
        held.push(target);
        for value in [date, local] {
            let temporary = body.temporary((Type::Mixed, None));
            before.push(mir::Statement::Set(temporary, self.value_of(body, value, Type::Mixed)?));
            held.push(temporary);
        }
        // What the call writes may hold nothing yet.
        for written in [raw, saving] {
            let value = match written {
                Expression::Variable(Variable::Direct(variable)) if !body.set.contains(variable.name) => {
                    mir::Expression::Null(Type::Mixed)
                }
                _ => self.value_of(body, written, Type::Mixed)?,
            };
            let temporary = body.temporary((Type::Mixed, None));
            before.push(mir::Statement::Set(temporary, value));
            held.push(temporary);
        }
        let passed = held.iter().map(|&local| mir::Expression::Local(local)).collect();
        let left = body.temporary((Type::Mixed, None));
        before.push(mir::Statement::Set(left, mir::Expression::Runtime("sharp_zone_offsets", Type::Mixed, passed)));
        let entry = |at: i64| {
            let array = mir::Expression::Cast(Type::Array, Box::new(mir::Expression::Local(left)));
            let at = mir::Expression::Int(at);

            mir::Expression::ArrayGet(Box::new(array), Box::new(boxed(Type::Int, at)))
        };
        let mut after = Vec::new();
        self.written_to(body, raw, entry(1), &mut after)?;
        self.written_to(body, saving, entry(2), &mut after)?;
        for local in held.into_iter().chain([left]) {
            after.push(mir::Statement::Set(local, mir::Expression::Null(Type::Mixed)));
        }

        Ok((mir::Expression::Around(before, Box::new(entry(0)), after), Some((Type::Mixed, None))))
    }

    /// The class of the object an expression gives.
    fn class_of(&mut self, body: &Body, expression: &mir::Expression) -> Option<usize> {
        match expression {
            mir::Expression::Local(local) => body.classes.get(local.0).copied().flatten(),
            // What says a call's arguments comes before it.
            mir::Expression::Then(_, value) => self.class_of(body, value),
            mir::Expression::Field(_, class, index) => self.used.get(class.0)?.properties.get(*index)?.kind.1,
            mir::Expression::Around(_, value, _) => self.class_of(body, value),
            mir::Expression::Instance(_, _, name, _) => self.class_named(name),
            mir::Expression::New(class, ..) | mir::Expression::Case(class, _) => Some(self.used.get(class.0)?.declared),
            mir::Expression::Invoke(slot, ..) => {
                let (interface, name) = self.slots.get(*slot)?.clone();
                let (held, method) = self.method_of(interface, &name)?;

                self.signature(held, method).ok()?.1?.1
            }
            mir::Expression::Call(function, _) => {
                let (class, name, bound) = self.called.get(function.0.checked_sub(self.first)?)?.clone();
                if name.starts_with(classes::FOUND_CASE) {
                    return Some(class);
                }
                let (held, method) = self.method_of(class, &name)?;
                let (kind, class) = self.signature(held, method).ok()?.1?;

                if kind == Type::Object && returns_static(method) { Some(bound) } else { class }
            }
            _ => None,
        }
    }

    /// The property an access reads, as its object, class, place and declaration.
    fn property(
        &mut self,
        body: &mut Body,
        access: &Access<'_>,
    ) -> Result<(mir::Expression, mir::ClassId, usize, Rc<Field<'program>>), Unsupported> {
        if let Access::StaticProperty(access) = access {
            return self.static_property(access);
        }
        let Access::Property(access) = access else {
            return self.refuse(access, "This access");
        };
        let ClassLikeMemberSelector::Identifier(name) = &access.property else {
            return self.refuse(access.object, "A computed property");
        };
        let (object, class) = self.object(body, access.object)?;
        let id = self.use_class(class)?;
        let Some(index) = self.property_at(id, name.value) else {
            return self.refuse(access.object, "A property the class does not declare");
        };
        let property = Rc::clone(&self.used[id.0].properties[index]);
        let below = self.closure(class).contains(&self.class) || self.closure(self.class).contains(&class);
        // A protected property is reached from a class that shares the class declaring it, as a sibling's object is.
        let declared = self.class_named(property.declared_by);
        let shared = !property.private
            && declared.is_some_and(|declared| {
                self.closure(declared).contains(&self.class) || self.closure(self.class).contains(&declared)
            });
        if !property.public && !below && !shared {
            return self.refuse(access.object, "A property PHP lets no other class reach");
        }

        Ok((object, id, index, property))
    }

    /// The static property an access reads, on the object that holds it.
    fn static_property(
        &mut self,
        access: &StaticPropertyAccess<'_>,
    ) -> Result<(mir::Expression, mir::ClassId, usize, Rc<Field<'program>>), Unsupported> {
        let Variable::Direct(variable) = &access.property else {
            return self.refuse(access, "A computed property");
        };
        let name = variable.name.strip_prefix(b"$").unwrap_or(variable.name);
        let class = self.class_of_name(access.class)?;
        // A class shares the static properties of the class it extends, unless it declares them again.
        for held in self.closure(class) {
            if !self.classes[held].is_class() {
                continue;
            }
            let id = self.use_statics(held)?;
            if let Some(index) = self.used[id.0].properties.iter().position(|property| property.name == name) {
                let property = Rc::clone(&self.used[id.0].properties[index]);
                let related = self.closure(held).contains(&self.class) || self.closure(self.class).contains(&held);
                if !property.public && !related {
                    return self.refuse(access, "A property PHP lets no other class reach");
                }

                return Ok((self.statics(held, id), id, index, property));
            }
        }

        self.refuse(access, "A property the class does not declare")
    }

    /// An array that a write changes: a local's, or a property's.
    fn array_place(&mut self, body: &mut Body, array: &Expression<'_>) -> Result<mir::Place, Unsupported> {
        if let Some(&(local, _)) = body.held.get(&assign::place_of(array)) {
            return Ok(mir::Place::Local(local));
        }
        match array {
            Expression::Variable(Variable::Direct(variable)) => {
                // A script's variable holds a value of any type, and a write makes one that is not there.
                let found = if self.dynamic() {
                    Some(self.store(body, array, variable.name, (Type::Mixed, None))?)
                } else {
                    let found = body.names.get(variable.name).copied().filter(|_| body.set.contains(variable.name));
                    found.filter(|local| matches!(body.locals.get(local.0), Some(Type::Array | Type::Mixed)))
                };
                match found {
                    Some(local) => Ok(mir::Place::Local(local)),
                    // A write into a variable that may hold nothing makes the array.
                    None if !self.script && self.written_unset(body, variable.name) => {
                        self.unsettle(array, variable.name)
                    }
                    None => self.refuse(array, "A write into what may not be an array"),
                }
            }
            Expression::Access(access) => {
                let (object, class, index, property) = self.property(body, access)?;
                if self.declared_hooks(&property).is_some() {
                    return self.refuse(array, "A write into an array that a property with hooks holds");
                }
                if !matches!(property.kind.0, Type::Array | Type::Mixed) || body.unset.contains(&index) {
                    return self.refuse(array, "A write into what may not be an array");
                }
                if self.celled(&property) {
                    return self.refuse(array, "A write into an array that a reference holds");
                }

                Ok(mir::Place::Field(object, class, index))
            }
            _ => self.refuse(array, "A write into an array that no variable or property holds"),
        }
    }

    /// The value of the expression whose entry is read, where it may be an object, whose `offsetGet` answers, or a text,
    /// whose entry is a byte of it.
    fn untyped(&mut self, body: &mut Body, held: &Expression<'_>) -> Result<Option<mir::Expression>, Unsupported> {
        if !self.asks_entries() {
            return Ok(None);
        }
        let (value, kind) = self.value(body, held)?;
        let value = match kind {
            Type::Mixed => value,
            Type::Object | Type::Text => boxed(kind, value),
            _ => return Ok(None),
        };
        self.offsets(&[b"offsetget", b"offsetexists"]);

        Ok(Some(value))
    }

    /// Has the program hold the methods an object's `[...]` calls, and PHP's exceptions, which one without them throws.
    fn offsets(&mut self, methods: &[&[u8]]) {
        self.named.extend(methods.iter().map(|method| method.to_vec()));
        self.raises = true;
    }

    /// Whether the program knows no type of what the place holds.
    fn untyped_place(&self, body: &Body, place: &mir::Place) -> bool {
        let kind = match place {
            mir::Place::Element(..) => None,
            mir::Place::Local(local) => body.locals.get(local.0).copied(),
            mir::Place::Field(_, class, index) => {
                let field = self.used.get(class.0).and_then(|used| used.properties.get(*index));
                field.map(|field| self.storage(field))
            }
        };

        kind == Some(Type::Mixed) && self.asks_entries()
    }

    /// Whether `[...]` on a value of no known type asks what the value is. A text's does not yet, and the classes
    /// written in a built-in's place hold nothing there but arrays.
    fn asks_entries(&self) -> bool {
        let class = &self.classes[self.class];

        !self.script && !self.scoped && (class.file != BUILT_IN || extended::is_whole(class.full))
    }

    /// The write of the value to the key, or to the end, of what the place holds.
    pub(super) fn entry_written(
        &mut self,
        body: &Body,
        place: mir::Place,
        key: Option<mir::Expression>,
        value: mir::Expression,
    ) -> mir::Statement {
        if !self.untyped_place(body, &place) {
            return match key {
                Some(key) => mir::Statement::ArraySet(place, key, value),
                None => mir::Statement::ArrayPush(place, value),
            };
        }
        self.offsets(&[b"offsetset"]);
        let (symbol, passed) = match key {
            Some(key) => ("sharp_offset_set", vec![key, value]),
            None => ("sharp_offset_push", vec![value]),
        };

        mir::Statement::Evaluate(mir::Expression::Mutate(symbol, Box::new(place), passed, None))
    }

    /// A write to a key of an array, or to its end.
    fn write_entry(
        &mut self,
        body: &mut Body,
        target: &Expression<'_>,
    ) -> Result<(mir::Place, Option<mir::Expression>), Unsupported> {
        let (array, index) = match target {
            Expression::ArrayAccess(access) => (access.array, Some(access.index)),
            Expression::ArrayAppend(append) => (append.array, None),
            _ => return self.refuse(target, "A write to anything but a variable, a property or an array"),
        };
        let place = self.array_place(body, array)?;
        let key = index.map(|index| self.value_of(body, index, Type::Mixed)).transpose()?;

        Ok((place, key))
    }

    /// `$one = &$object->name`, which makes the variable hold the shared value the property holds.
    fn variable_bound(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        (name, holder): (&[u8], mir::Local),
        source: &Access<'_>,
    ) -> Result<mir::Statement, Unsupported> {
        // A property of an object of no known class is shared by the object and its name, which each read and write finds.
        if let Access::Property(access) = source
            && let ClassLikeMemberSelector::Identifier(property) = &access.property
            && !is_this(access.object)
        {
            let object = self.value_of(body, access.object, Type::Object)?;
            if self.class_of(body, &object).is_none() {
                body.set.insert(name.to_vec());
                let given = vec![boxed(Type::Object, object), mir::Expression::Text(property.value.to_vec())];
                let cell = mir::Expression::Runtime("sharp_property_share", Type::Object, given);

                return Ok(mir::Statement::Set(holder, cell));
            }
        }
        let (object, class, index, field) = self.property(body, source)?;
        if !self.celled(&field) {
            return self.refuse(expression, "A reference of this form");
        }
        body.set.insert(name.to_vec());
        let cell = mir::Expression::Field(Box::new(object), class, index);

        Ok(mir::Statement::Set(holder, cell))
    }

    /// `$object->name = &$one`, which makes the property hold the shared value a variable or a static property holds.
    fn bound_property(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        access: &Access<'_>,
        source: &Expression<'_>,
    ) -> Result<mir::Statement, Unsupported> {
        // An entry of an array is shared, and the property takes the shared value.
        if let Expression::ArrayAccess(_) | Expression::ArrayAppend(_) = source {
            let (object, class, index, property) = self.property(body, access)?;
            if !self.celled(&property) {
                return self.refuse(expression, "A reference of this form");
            }
            let (array, key) = match source {
                Expression::ArrayAccess(entry) => (entry.array, Some(entry.index)),
                Expression::ArrayAppend(append) => (append.array, None),
                _ => return self.refuse(expression, "A reference of this form"),
            };
            let holder = body.temporary((Type::Object, None));
            let shared = self.entry_bound(body, (None, holder), array, key, false)?;
            let set =
                mir::Expression::SetField(Box::new(object), class, index, Box::new(mir::Expression::Local(holder)));

            return Ok(mir::Statement::If {
                condition: mir::Expression::Bool(true),
                then: vec![shared, mir::Statement::Evaluate(set)],
                otherwise: Vec::new(),
            });
        }
        let held = match source {
            Expression::Variable(Variable::Direct(one)) => {
                let holder = body.shared.get(one.name).copied().inspect(|_| {
                    body.set.insert(one.name.to_vec());
                });
                holder.map(mir::Expression::Local)
            }
            Expression::Access(held @ (Access::StaticProperty(_) | Access::Property(_))) => {
                let (statics, class, index, field) = self.property(body, held)?;
                let cell = mir::Expression::Field(Box::new(statics), class, index);
                self.celled(&field).then_some(cell)
            }
            _ => None,
        };
        let (object, class, index, property) = self.property(body, access)?;
        let Some(held) = held.filter(|_| self.celled(&property)) else {
            return self.refuse(expression, "A reference of this form");
        };

        Ok(mir::Statement::Evaluate(mir::Expression::SetField(Box::new(object), class, index, Box::new(held))))
    }

    /// `$one = &$array[$key]`, which makes the entry hold a shared value and gives it to `$one`, and
    /// `$array[$key] = &$one`, which gives the entry the value `$one` holds, as `$array[] = &$one` gives a new one.
    fn referenced_entry(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        target: &Expression<'_>,
        source: &Expression<'_>,
    ) -> Result<mir::Statement, Unsupported> {
        let (name, array, index, binds) = match (target, source) {
            (
                Expression::ArrayAccess(_) | Expression::ArrayAppend(_),
                Expression::ArrayAccess(_) | Expression::ArrayAppend(_),
            ) => return self.entry_bound_to_entry(body, target, source),
            (Expression::Variable(Variable::Direct(one)), Expression::ArrayAccess(access)) => {
                (one.name, access.array, Some(access.index), false)
            }
            (Expression::Variable(Variable::Direct(one)), Expression::ArrayAppend(append)) => {
                (one.name, append.array, None, false)
            }
            (Expression::ArrayAccess(access), Expression::Variable(Variable::Direct(one))) => {
                (one.name, access.array, Some(access.index), true)
            }
            (Expression::ArrayAppend(append), Expression::Variable(Variable::Direct(one))) => {
                (one.name, append.array, None, true)
            }
            _ => return self.refuse(expression, "A reference of this form"),
        };
        let Some(&holder) = body.shared.get(name) else {
            return self.refuse(expression, "A reference of this form");
        };
        if !body.held.contains_key(&assign::place_of(array))
            && let Some(taken) = self.referenced_nested(body, expression, (target, source))?
        {
            return Ok(taken);
        }

        self.entry_bound(body, (Some(name), holder), array, index, binds)
    }

    /// `$array[$one] = &$array[$other]`, which makes the first entry hold the shared value the second has.
    fn entry_bound_to_entry(
        &mut self,
        body: &mut Body,
        target: &Expression<'_>,
        source: &Expression<'_>,
    ) -> Result<mir::Statement, Unsupported> {
        type Entry<'arena> = (&'arena Expression<'arena>, Option<&'arena Expression<'arena>>);
        fn entry<'arena>(expression: &Expression<'arena>) -> Option<Entry<'arena>> {
            match expression {
                Expression::ArrayAccess(entry) => Some((entry.array, Some(entry.index))),
                Expression::ArrayAppend(append) => Some((append.array, None)),
                _ => None,
            }
        }
        let (Some((from, from_key)), Some((into, into_key))) = (entry(source), entry(target)) else {
            return self.refuse(target, "A reference of this form");
        };
        let holder = body.temporary((Type::Object, None));
        let shared = self.entry_bound(body, (None, holder), from, from_key, false)?;
        let bound = self.entry_bound(body, (None, holder), into, into_key, true)?;

        Ok(mir::Statement::If {
            condition: mir::Expression::Bool(true),
            then: vec![shared, bound],
            otherwise: Vec::new(),
        })
    }

    /// Makes the entry of the array hold the shared value the holder has (`binds`), or the holder hold the shared
    /// value the entry has.
    fn entry_bound(
        &mut self,
        body: &mut Body,
        (name, holder): (Option<&[u8]>, mir::Local),
        array: &Expression<'_>,
        index: Option<&Expression<'_>>,
        binds: bool,
    ) -> Result<mir::Statement, Unsupported> {
        // An array that a variable holds by reference is taken into a local of its own, which the entry's share or
        // bind changes, and which is set back before the variable holds another value.
        let held_array = match array {
            Expression::Variable(Variable::Direct(one)) => body.shared.get(one.name).copied(),
            _ => None,
        };
        let mut before = Vec::new();
        let place = match held_array {
            Some(held) => {
                let local = body.temporary((Type::Mixed, None));
                let given = vec![mir::Expression::Local(held)];
                let read = mir::Expression::Runtime("sharp_shared_get", Type::Mixed, given);
                before.push(mir::Statement::Set(local, read));

                mir::Place::Local(local)
            }
            None => self.array_place(body, array)?,
        };
        let any = matches!(place, mir::Place::Local(local) if body.locals[local.0] == Type::Mixed);
        let key = index.map(|index| self.value_of(body, index, Type::Mixed)).transpose()?;
        body.set.extend(name.map(<[u8]>::to_vec));

        let mut ran = before;
        if binds {
            let symbol = match (&key, any) {
                (Some(_), true) => "sharp_mixed_bind",
                (Some(_), false) => "sharp_array_bind",
                (None, true) => "sharp_mixed_bind_next",
                (None, false) => "sharp_array_bind_next",
            };
            let given = key.into_iter().chain([mir::Expression::Local(holder)]).collect();
            ran.push(mir::Statement::Evaluate(mir::Expression::Mutate(symbol, Box::new(place.clone()), given, None)));
        } else {
            let symbol = match (&key, any) {
                (Some(_), true) => "sharp_mixed_share",
                (Some(_), false) => "sharp_array_share",
                (None, true) => "sharp_mixed_share_next",
                (None, false) => "sharp_array_share_next",
            };
            let given = key.into_iter().collect();
            let shared = mir::Expression::Mutate(symbol, Box::new(place.clone()), given, Some(Type::Object));
            // The variable that held the array lets go of it only after the array is set back into it.
            let bound = body.temporary((Type::Object, None));
            ran.push(mir::Statement::Set(bound, shared));
            if let (Some(held), mir::Place::Local(local)) = (held_array, &place) {
                let given = vec![mir::Expression::Local(held), mir::Expression::Local(*local)];
                let set = mir::Expression::Runtime("sharp_shared_set", Type::Bool, given);
                ran.push(mir::Statement::Evaluate(set));
            }
            ran.push(mir::Statement::Set(holder, mir::Expression::Local(bound)));

            return Ok(mir::Statement::If { condition: mir::Expression::Bool(true), then: ran, otherwise: Vec::new() });
        }
        if let (Some(held), mir::Place::Local(local)) = (held_array, &place) {
            let given = vec![mir::Expression::Local(held), mir::Expression::Local(*local)];
            ran.push(mir::Statement::Evaluate(mir::Expression::Runtime("sharp_shared_set", Type::Bool, given)));
        }

        Ok(mir::Statement::If { condition: mir::Expression::Bool(true), then: ran, otherwise: Vec::new() })
    }

    /// What `+=` and its like write: the current value with the operand, or with `.` for none.
    fn combined(
        &mut self,
        node: &Expression<'_>,
        operator: Option<mir::Binary>,
        current: Value,
        operand: Value,
    ) -> Result<Value, Unsupported> {
        match operator {
            Some(operator) => self.arithmetic(node, operator, current, operand),
            None => {
                let parts = vec![self.as_text(node, current)?, self.as_text(node, operand)?];
                Ok((mir::Expression::Join(parts), Type::Text))
            }
        }
    }

    /// A call, an assignment, an increment or a decrement, which a statement runs for what it does.
    fn effect(&mut self, body: &mut Body, expression: &Expression<'_>) -> Result<mir::Statement, Unsupported> {
        if let Expression::Assignment(assignment) = expression
            && let Expression::Variable(Variable::Direct(variable)) = assignment.lhs
        {
            self.take_closure(variable.name, assignment.rhs);
        }
        // None writes the value itself, and `Some(None)` is `.=`.
        let (target, operator, value) = match expression {
            Expression::Call(Call::Function(call)) => {
                if let Some((call, _)) = self.free_call(body, expression, call)? {
                    return Ok(mir::Statement::Evaluate(call));
                }
                return Ok(mir::Statement::Evaluate(self.function_call(body, expression, call)?.0));
            }
            Expression::Call(Call::Method(_) | Call::NullSafeMethod(_) | Call::StaticMethod(_)) => {
                self.discarded = true;
                let (call, _) = self.call(body, expression)?;
                return Ok(mir::Statement::Evaluate(call));
            }
            Expression::Instantiation(new) => {
                return Ok(mir::Statement::Evaluate(self.instantiation(body, expression, new)?.0));
            }
            Expression::AnonymousClass(node) => {
                return Ok(mir::Statement::Evaluate(self.anonymous_object(body, expression, node)?.0));
            }
            Expression::Clone(clone) if self.script => {
                return Ok(mir::Statement::Evaluate(self.cloned(body, expression, clone)?));
            }
            Expression::Match(found) => {
                return Ok(mir::Statement::Evaluate(self.matched(body, found)?.0));
            }
            Expression::Yield(yielded) if self.script || body.suspends => {
                return Ok(mir::Statement::Evaluate(self.yielded(body, yielded)?.0));
            }
            Expression::Construct(Construct::Print(print)) => {
                let text = self.text_of(body, print.value)?;
                return Ok(echoed(text));
            }
            Expression::Construct(
                Construct::Exit(_)
                | Construct::Die(_)
                | Construct::Eval(_)
                | Construct::Include(_)
                | Construct::IncludeOnce(_)
                | Construct::Require(_)
                | Construct::RequireOnce(_),
            ) => {
                return Ok(mir::Statement::Evaluate(self.value(body, expression)?.0));
            }
            Expression::Assignment(assignment)
                if self.script && matches!(assignment.operator, AssignmentOperator::Coalesce(_)) =>
            {
                return self.script_assign(body, expression, assignment.lhs, None, assignment.rhs);
            }
            Expression::Assignment(assignment) if matches!(assignment.operator, AssignmentOperator::Coalesce(_)) => {
                return self.coalesce_assigned(body, assignment.lhs, assignment.rhs);
            }
            Expression::Assignment(assignment)
                if !self.script
                    && !self.scoped
                    && assignment.operator.is_assign()
                    && let Expression::Variable(variable @ (Variable::Indirect(_) | Variable::Nested(_))) =
                        assignment.lhs =>
            {
                return self.named_write(body, variable, assignment.rhs);
            }
            Expression::Assignment(assignment)
                if matches!(assignment.operator, AssignmentOperator::Assign(_))
                    && matches!(assignment.lhs, Expression::Array(_) | Expression::List(_)) =>
            {
                return self.destructuring(body, assignment.lhs, assignment.rhs);
            }
            Expression::Assignment(assignment)
                if assignment.operator.is_assign()
                    && let Expression::UnaryPrefix(prefix) = assignment.rhs
                    && matches!(prefix.operator, UnaryPrefixOperator::Reference(_))
                    && let Expression::Variable(Variable::Direct(one)) = assignment.lhs
                    && let Expression::Variable(Variable::Direct(other)) = prefix.operand
                    && let (Some(&holder), Some(&held)) = (body.shared.get(one.name), body.shared.get(other.name)) =>
            {
                body.set.extend([one.name.to_vec(), other.name.to_vec()]);
                return Ok(mir::Statement::Set(holder, mir::Expression::Local(held)));
            }
            // `$one = $other = &call()`: the second binds to the reference, and the first takes its value.
            Expression::Assignment(assignment)
                if assignment.operator.is_assign()
                    && let Expression::Assignment(inner) = assignment.rhs
                    && inner.operator.is_assign()
                    && let Expression::UnaryPrefix(prefix) = inner.rhs
                    && matches!(prefix.operator, UnaryPrefixOperator::Reference(_)) =>
            {
                let bound = self.effect(body, assignment.rhs)?;
                let value = self.value_of(body, inner.lhs, Type::Mixed)?;
                let mut ran = vec![bound];
                self.written_to(body, assignment.lhs, value, &mut ran)?;

                return Ok(mir::Statement::If {
                    condition: mir::Expression::Bool(true),
                    then: ran,
                    otherwise: Vec::new(),
                });
            }
            Expression::Assignment(assignment)
                if assignment.operator.is_assign()
                    && let Expression::UnaryPrefix(prefix) = assignment.rhs
                    && matches!(prefix.operator, UnaryPrefixOperator::Reference(_))
                    && let Expression::Variable(Variable::Direct(one)) = assignment.lhs
                    && matches!(prefix.operand, Expression::Call(Call::Method(_) | Call::StaticMethod(_)))
                    && let Some(&holder) = body.shared.get(one.name) =>
            {
                body.set.insert(one.name.to_vec());
                self.reference_call = true;
                let (taken, kind) = self.call(body, prefix.operand)?;
                self.reference_call = false;
                if kind != Some((Type::Object, None)) {
                    return self.refuse(expression, "A reference of this form");
                }

                return Ok(mir::Statement::Set(holder, taken));
            }
            Expression::Assignment(assignment)
                if assignment.operator.is_assign()
                    && let Expression::UnaryPrefix(prefix) = assignment.rhs
                    && matches!(prefix.operator, UnaryPrefixOperator::Reference(_))
                    && let Expression::Variable(Variable::Direct(one)) = assignment.lhs
                    && let Expression::Access(held @ (Access::StaticProperty(_) | Access::Property(_))) =
                        prefix.operand
                    && let Some(&holder) = body.shared.get(one.name) =>
            {
                return self.variable_bound(body, expression, (one.name, holder), held);
            }
            Expression::Assignment(assignment)
                if assignment.operator.is_assign()
                    && let Expression::UnaryPrefix(prefix) = assignment.rhs
                    && matches!(prefix.operator, UnaryPrefixOperator::Reference(_))
                    && let Expression::Access(access @ Access::Property(_)) = assignment.lhs =>
            {
                return self.bound_property(body, expression, access, prefix.operand);
            }
            Expression::Assignment(assignment)
                if assignment.operator.is_assign()
                    && let Expression::UnaryPrefix(prefix) = assignment.rhs
                    && matches!(prefix.operator, UnaryPrefixOperator::Reference(_)) =>
            {
                return self.referenced_entry(body, expression, assignment.lhs, prefix.operand);
            }
            // The runtime's operator makes the `float` that the method asks for.
            Expression::Assignment(assignment)
                if !self.script
                    && assignment.operator.is_assign()
                    && let Expression::Variable(Variable::Direct(one)) = assignment.lhs
                    && self.weighed.contains(one.name)
                    && let Some((one, two, operator)) = past_range(assignment.rhs) =>
            {
                let lhs = self.value(body, one)?;
                let rhs = match two {
                    Some(two) => self.value(body, two)?,
                    None => (mir::Expression::Int(-1), Type::Int),
                };
                let (value, _) = self.mixed(assignment.rhs, operator, lhs, rhs)?;
                let mut ran = Vec::new();
                self.written_to(body, assignment.lhs, value, &mut ran)?;

                return Ok(mir::Statement::If {
                    condition: mir::Expression::Bool(true),
                    then: ran,
                    otherwise: Vec::new(),
                });
            }
            Expression::Assignment(assignment) => {
                let operator = match assignment.operator {
                    AssignmentOperator::Assign(_) => None,
                    _ => match operators::compound(&assignment.operator) {
                        Some(operator) => Some(operator),
                        None => return self.refuse(expression, "This assignment"),
                    },
                };
                if matches!(assignment.lhs, Expression::ArrayAccess(_) | Expression::ArrayAppend(_)) {
                    if let Some(operator) = operator
                        && self.script
                    {
                        return self.script_assign(body, expression, assignment.lhs, Some(operator), assignment.rhs);
                    }
                    if operator.is_some() {
                        return self.refuse(expression, "This assignment to an array's entry");
                    }
                    if let Some(written) = self.text_written(body, assignment.lhs, assignment.rhs)? {
                        return Ok(written);
                    }
                    let value = self.value_of(body, assignment.rhs, Type::Mixed)?;
                    if let Some(written) = self.object_written(body, assignment.lhs, &value)? {
                        return Ok(written);
                    }
                    let (place, key) = self.write_entry(body, assignment.lhs)?;
                    return Ok(self.entry_written(body, place, key, value));
                }
                (assignment.lhs, operator, Some(assignment.rhs))
            }
            Expression::UnaryPostfix(unary) => match unary.operator {
                UnaryPostfixOperator::PostIncrement(_) => (unary.operand, Some(Some(mir::Binary::Add)), None),
                UnaryPostfixOperator::PostDecrement(_) => (unary.operand, Some(Some(mir::Binary::Subtract)), None),
            },
            Expression::UnaryPrefix(unary) => match unary.operator {
                UnaryPrefixOperator::PreIncrement(_) => (unary.operand, Some(Some(mir::Binary::Add)), None),
                UnaryPrefixOperator::PreDecrement(_) => (unary.operand, Some(Some(mir::Binary::Subtract)), None),
                _ => return self.dropped(body, expression),
            },
            _ => return self.dropped(body, expression),
        };
        if let Some(written) = self.foreign_static_write(body, target, operator, value)? {
            return Ok(written);
        }
        if let Some(written) = self.loose_write(body, target, operator, value)? {
            return Ok(written);
        }
        let one = (mir::Expression::Int(1), Type::Int);
        match target {
            Expression::ArrayAccess(_) if operator == Some(Some(mir::Binary::Add)) && value.is_none() => {
                match self.write_entry(body, target)? {
                    (array, _) if self.untyped_place(body, &array) => {
                        self.refuse(target, "An increment of an entry of a value of no known type")
                    }
                    (array, Some(key)) => Ok(mir::Statement::ArrayIncrement(array, key)),
                    (_, None) => self.refuse(target, "An increment of no key"),
                }
            }
            Expression::Variable(Variable::Direct(variable)) if !is_this(target) => {
                let (value, kind) = match (operator, value) {
                    (None, Some(value)) => {
                        let (value, kind) = self.value(body, value)?;
                        let class = if kind == Type::Object { self.class_of(body, &value) } else { None };
                        (value, (kind, class))
                    }
                    (Some(operator), value) => {
                        let current = self.value(body, target)?;
                        let operand = match value {
                            Some(value) => self.value(body, value)?,
                            None => one,
                        };
                        let (value, kind) = self.combined(expression, operator, current, operand)?;
                        (value, (kind, None))
                    }
                    (None, None) => return self.refuse(expression, "This assignment"),
                };
                if let Some(&holder) = body.shared.get(variable.name) {
                    body.set.insert(variable.name.to_vec());
                    let given = vec![mir::Expression::Local(holder), boxed(kind.0, value)];
                    let set = mir::Expression::Runtime("sharp_shared_set", Type::Bool, given);
                    return Ok(mir::Statement::Evaluate(set));
                }
                let held = body.names.get(variable.name).is_some_and(|local| body.locals[local.0] == Type::Mixed);
                let any = held || self.dynamic() || self.widened.contains(variable.name);
                let (value, kind) = if any { (boxed(kind.0, value), (Type::Mixed, None)) } else { (value, kind) };
                let local = self.store(body, target, variable.name, kind)?;

                Ok(mir::Statement::Set(local, value))
            }
            Expression::Access(access) => {
                let (mut object, class, index, property) = self.property(body, access)?;
                // What makes the object runs once, before the property is read and then written.
                let mut first = Vec::new();
                if operator.is_some()
                    && matches!(access, Access::Property(_))
                    && !matches!(object, mir::Expression::Local(_))
                {
                    let held = body.temporary((Type::Object, Some(self.used[class.0].declared)));
                    first.push(mir::Statement::Set(held, std::mem::replace(&mut object, mir::Expression::Local(held))));
                }
                let class_written = self.classes.iter().find(|held| held.full == property.declared_by);
                let class_written = class_written.map_or_else(Vec::new, |held| held.full.to_vec());
                let told = [
                    b"Cannot assign \0 to property ".as_slice(),
                    &class_written,
                    b"::$",
                    property.name,
                    b" of type ",
                    &property.written,
                ]
                .concat();
                let value = match (operator, value) {
                    (None, Some(value)) => self.value_as(body, value, property.kind, &told)?,
                    (Some(operator), value) => {
                        if first.is_empty() && body.unset.contains(&index) {
                            return self.refuse(expression, "This write to a property");
                        }
                        let read = self.field_read(body, object.clone(), (class, index), &property, expression)?;
                        let operand = match value {
                            Some(value) => self.value(body, value)?,
                            None => one,
                        };
                        let combined = self.combined(expression, operator, (read, property.kind.0), operand)?;
                        self.coerced(expression, combined, property.kind.0, &told)?
                    }
                    (None, None) => return self.refuse(expression, "This assignment"),
                };

                let mut value = self.checked(property.check, value, &told);
                if let mir::Expression::Checked(.., classes) = &mut value {
                    classes.clone_from(&property.classes);
                }

                // A `set` hook that writes the property settles it, as a plain write does.
                if operator.is_none()
                    && matches!(access, Access::Property(of) if is_this(of.object))
                    && self.hook_writes(&property)
                {
                    body.unset.remove(&index);
                }

                let written = self.property_changed(body, object, (class, index), &property, value);
                if first.is_empty() {
                    return Ok(written);
                }
                first.push(written);

                Ok(mir::Statement::If { condition: mir::Expression::Bool(true), then: first, otherwise: Vec::new() })
            }
            _ => self.refuse(target, "A write to anything but a variable, a property or an array"),
        }
    }

    /// The check a value runs where it is held as a scalar or an array, which the file's `strict_types` is part of.
    fn mask_of(&self, kind: Type) -> Option<u64> {
        let mask = match kind {
            Type::Bool => BOOL,
            Type::Int => INT,
            Type::Float => FLOAT,
            Type::Text => STRING,
            Type::Array => ARRAY,
            Type::Object => OBJECT,
            _ => return None,
        };

        Some(mask | self.classes[self.text].strict)
    }

    /// The expression as a value of the type, which an `int` becomes a `float` for, as PHP passes it.
    fn value_of(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        kind: Type,
    ) -> Result<mir::Expression, Unsupported> {
        self.value_told(body, expression, kind, UNTOLD)
    }

    /// `value_of`, whose check says `told` where it fails.
    fn value_told(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        kind: Type,
        told: &[u8],
    ) -> Result<mir::Expression, Unsupported> {
        let value = self.value(body, expression)?;
        self.coerced(expression, value, kind, told)
    }

    /// The value, of the type it was found with, as one of the type.
    fn coerced(
        &mut self,
        expression: &impl HasSpan,
        value: Value,
        kind: Type,
        told: &[u8],
    ) -> Result<mir::Expression, Unsupported> {
        match value {
            (value, found) if found == kind => Ok(value),
            (value, Type::Int) if kind == Type::Float => Ok(mir::Expression::IntToFloat(Box::new(value))),
            (value, found) if kind == Type::Mixed => Ok(boxed(found, value)),
            // A text place takes the text of an object that has `__toString`, as PHP's coercion gives it.
            (value, Type::Object) if kind == Type::Text && self.classes[self.text].strict == 0 => {
                Ok(self.text_of_object(value))
            }
            (value, found) => match self.mask_of(kind).filter(|_| found != Type::Object) {
                Some(mask) => {
                    let checked = self.check(mask, boxed(found, value), told);
                    Ok(mir::Expression::Cast(kind, Box::new(checked)))
                }
                None => self.refuse(expression, "A value of another type than its place"),
            },
        }
    }

    /// Whether PHP reads the expression as `true`.
    fn truth(&mut self, body: &mut Body, expression: &Expression<'_>) -> Result<mir::Expression, Unsupported> {
        match self.value(body, expression)? {
            (value, Type::Bool) => Ok(value),
            // A value of a class is an object, which PHP reads as `true`: a type that may hold nothing is of any type.
            (value, Type::Object) => Ok(mir::Expression::Then(Box::new(value), Box::new(mir::Expression::Bool(true)))),
            (value, kind) => Ok(mir::Expression::Cast(Type::Bool, Box::new(boxed(kind, value)))),
        }
    }

    /// `first ?: otherwise`, which works `first` out once.
    fn elvis(
        &mut self,
        body: &mut Body,
        first: &Expression<'_>,
        otherwise: &Expression<'_>,
    ) -> Result<Value, Unsupported> {
        let (value, left) = self.value(body, first)?;
        // An object is `true`, so `otherwise` never runs.
        if left == Type::Object {
            return Ok((value, left));
        }
        let held = body.temporary((left, None));
        let mut then = mir::Expression::Local(held);
        let condition = match left {
            Type::Bool => mir::Expression::Local(held),
            _ => mir::Expression::Cast(Type::Bool, Box::new(boxed(left, mir::Expression::Local(held)))),
        };
        let (mut otherwise, right) = self.value(body, otherwise)?;
        // Two sides of different types, or an object, give a value of any type.
        let mut kind = left;
        if left != right || right == Type::Object {
            then = boxed(left, then);
            otherwise = boxed(right, otherwise);
            kind = Type::Mixed;
        }
        let chosen = mir::Expression::Conditional(Box::new(condition), Box::new(then), Box::new(otherwise));

        Ok((mir::Expression::Around(vec![mir::Statement::Set(held, value)], Box::new(chosen), Vec::new()), kind))
    }

    /// The expression as a value of the type and, for an object, of the class.
    fn value_as(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        (kind, class): Kind,
        told: &[u8],
    ) -> Result<mir::Expression, Unsupported> {
        let value = match (kind, class) {
            (Type::Object, Some(wanted)) => match self.value(body, expression)? {
                (value, Type::Mixed) => return self.instance(wanted, value, told),
                (value, Type::Object) => value,
                _ => return self.refuse(expression, "A value of another type than its place"),
            },
            _ => self.value_told(body, expression, kind, told)?,
        };
        if let Some(wanted) = class
            && self.class_of(body, &value).is_none_or(|found| !self.closure(found).contains(&wanted))
        {
            if self.class_of(body, &value).is_some_and(|found| !self.may_be(found, wanted)) {
                return self.refuse(expression, "An object of another class than its place");
            }
            return self.instance(wanted, boxed(Type::Object, value), told);
        }

        Ok(value)
    }

    /// `+`, `-`, `*` and `%`. An `int` result past its range throws here, where PHP makes a `float`, unless either side
    /// is a value of any type, or the method asks the result's type.
    fn arithmetic(
        &self,
        node: &impl HasSpan,
        operator: mir::Binary,
        lhs: Value,
        rhs: Value,
    ) -> Result<Value, Unsupported> {
        if self.script && operators::loose(operator) {
            return self.loose_operator(node, operator, lhs, rhs);
        }
        if operator == mir::Binary::Divide {
            return self.mixed(node, MixedOperator::Divide, lhs, rhs);
        }
        if !matches!(
            operator,
            mir::Binary::Add | mir::Binary::Subtract | mir::Binary::Multiply | mir::Binary::Remainder
        ) {
            return self.bitwise(node, operator, lhs, rhs);
        }
        let number = |kind| matches!(kind, Type::Int | Type::Float);
        let both = number(lhs.1) && number(rhs.1);
        // The runtime throws the `DivisionByZeroError` a package catches, so a `%` that may divide by zero is its.
        let remainder = operator == mir::Binary::Remainder;
        let checked = remainder && !self.script && !never_zero(&rhs.0);
        // An `int` past its range is a `float`, so a sum of two is of any type unless it is known to be in range.
        let past = lhs.1 == Type::Int && rhs.1 == Type::Int && !remainder && !self.bounded;
        let past = past && !never_past(operator, &lhs.0, &rhs.0);
        if both && !past && !checked && !(remainder && (lhs.1 == Type::Float || rhs.1 == Type::Float)) {
            let (lhs, rhs, kind) = self.alike(node, lhs, rhs)?;

            return Ok((mir::Expression::Binary(operator, kind, Box::new(lhs), Box::new(rhs)), kind));
        }
        let mixed = match operator {
            mir::Binary::Add => MixedOperator::Add,
            mir::Binary::Subtract => MixedOperator::Subtract,
            mir::Binary::Multiply => MixedOperator::Multiply,
            mir::Binary::Remainder => MixedOperator::Remainder,
            _ => return self.refuse(node, "This operator"),
        };

        let ints = checked && lhs.1 == Type::Int && rhs.1 == Type::Int;
        let (result, kind) = self.mixed(node, mixed, lhs, rhs)?;
        if ints {
            return Ok((mir::Expression::Cast(Type::Int, Box::new(result)), Type::Int));
        }

        Ok((result, kind))
    }

    /// An operator on two values of any type.
    fn mixed(
        &self,
        node: &impl HasSpan,
        operator: MixedOperator,
        (lhs, left): Value,
        (rhs, right): Value,
    ) -> Result<Value, Unsupported> {
        if left == Type::Object || right == Type::Object {
            let compares = matches!(
                operator,
                MixedOperator::Identical
                    | MixedOperator::NotIdentical
                    | MixedOperator::Equal
                    | MixedOperator::NotEqual
                    | MixedOperator::Less
                    | MixedOperator::LessOrEqual
                    | MixedOperator::Greater
                    | MixedOperator::GreaterOrEqual
                    | MixedOperator::Compare
            );
            if !compares {
                return self.refuse(node, "This operator on an object");
            }
        }
        let (lhs, rhs) = (Box::new(boxed(left, lhs)), Box::new(boxed(right, rhs)));

        Ok((mir::Expression::Mixed(operator, lhs, rhs), Type::Mixed))
    }

    /// Two values of one type, an `int` beside a `float` made one.
    fn alike(
        &self,
        node: &impl HasSpan,
        (lhs, left): Value,
        (rhs, right): Value,
    ) -> Result<(mir::Expression, mir::Expression, Type), Unsupported> {
        let float = |value| mir::Expression::IntToFloat(Box::new(value));
        match (left, right) {
            _ if left == right => Ok((lhs, rhs, left)),
            (Type::Int, Type::Float) => Ok((float(lhs), rhs, Type::Float)),
            (Type::Float, Type::Int) => Ok((lhs, float(rhs), Type::Float)),
            _ => self.refuse(node, "An operator on values of two types"),
        }
    }

    fn value_read(&mut self, body: &mut Body, expression: &Expression<'_>) -> Result<Value, Unsupported> {
        let loads = self.loads(expression);
        let (value, kind) = self.value_loaded(body, expression)?;
        let value = loads.into_iter().rfold(value, |then, load| mir::Expression::Then(Box::new(load), Box::new(then)));

        Ok((value, kind))
    }

    /// The expression's value, once the files of the class it names have run.
    fn value_loaded(&mut self, body: &mut Body, expression: &Expression<'_>) -> Result<Value, Unsupported> {
        if let Some((local, kind)) = body.held.get(&assign::place_of(expression)) {
            return Ok((mir::Expression::Local(*local), *kind));
        }
        match expression {
            Expression::Parenthesized(inner) => self.value(body, inner.expression),
            Expression::Assignment(assignment) => self.assigned(body, expression, assignment.lhs),
            Expression::Literal(Literal::Integer(integer)) => {
                match integer.value.and_then(|value| i64::try_from(value).ok()) {
                    Some(value) => Ok((mir::Expression::Int(value), Type::Int)),
                    None => self.refuse(expression, "An `int` past its range"),
                }
            }
            Expression::Literal(Literal::Float(float)) => {
                Ok((mir::Expression::Float(float.value.into_inner()), Type::Float))
            }
            Expression::MagicConstant(constant) => self.magic_constant(constant),
            Expression::Literal(Literal::Null(_)) => Ok((mir::Expression::Null(Type::Mixed), Type::Mixed)),
            Expression::Literal(Literal::True(_)) => Ok((mir::Expression::Bool(true), Type::Bool)),
            Expression::Literal(Literal::False(_)) => Ok((mir::Expression::Bool(false), Type::Bool)),
            Expression::Literal(Literal::String(string)) => match string.value {
                Some(value) => Ok((mir::Expression::Text(value.to_vec()), Type::Text)),
                None => self.refuse(expression, "This `string`"),
            },
            Expression::Array(array) => self.array_of(body, expression, array.elements.iter()),
            Expression::LegacyArray(array) => self.array_of(body, expression, array.elements.iter()),
            Expression::Variable(variable @ (Variable::Indirect(_) | Variable::Nested(_)))
                if !self.script && !self.scoped =>
            {
                self.named_read(body, expression, variable)
            }
            Expression::ArrayAccess(access) => {
                if let Some(held) = self.untyped(body, access.array)? {
                    let key = self.value_of(body, access.index, Type::Mixed)?;
                    let read = mir::Expression::Runtime("sharp_offset_get", Type::Mixed, vec![held, key]);

                    return Ok((read, Type::Mixed));
                }
                // A script reads an entry of a value of any type, as of a `string`.
                let array = if self.script {
                    match self.value(body, access.array)? {
                        (value, Type::Array | Type::Mixed) => value,
                        (value, kind) => boxed(kind, value),
                    }
                } else {
                    self.value_of(body, access.array, Type::Array)?
                };
                let key = Box::new(self.value_of(body, access.index, Type::Mixed)?);
                Ok((mir::Expression::ArrayGet(Box::new(array), key), Type::Mixed))
            }
            // The text runs in the interpreter, which a program that evals links.
            Expression::Construct(Construct::Exit(exit)) => self.exited(body, expression, exit.arguments.as_ref()),
            Expression::Construct(Construct::Die(die)) => self.exited(body, expression, die.arguments.as_ref()),
            Expression::Construct(Construct::Eval(eval)) => {
                let text = self.text_of(body, eval.value)?;
                self.runs_text = true;
                self.evals = true;
                let file = format!("{}({}){EVALUATED}", self.file, self.line_of(expression));
                let arguments = vec![text, mir::Expression::Text(file.into_bytes())];

                Ok((self.text_run(body, expression, "sharp_eval", arguments)?, Type::Mixed))
            }
            Expression::Construct(Construct::Include(include)) => {
                self.included(body, expression, include.value, "sharp_include", false)
            }
            Expression::Construct(Construct::IncludeOnce(include)) => {
                self.included(body, expression, include.value, "sharp_include", true)
            }
            Expression::Construct(Construct::Require(require)) => {
                self.included(body, expression, require.value, "sharp_require", false)
            }
            Expression::Construct(Construct::RequireOnce(require)) => {
                self.included(body, expression, require.value, "sharp_require", true)
            }
            Expression::Construct(Construct::Empty(empty)) if self.script => {
                Ok((self.script_empty(body, empty.value)?, Type::Bool))
            }
            Expression::Construct(Construct::Isset(isset)) => {
                if self.script {
                    let held = self.script_isset(body, isset.values.iter().copied())?;

                    return Ok((held, Type::Bool));
                }
                Ok((self.method_isset(body, isset.values.iter().copied())?, Type::Bool))
            }
            Expression::Variable(Variable::Direct(variable)) => {
                if variable.name == b"$this" && !body.unset.is_empty() {
                    return self.refuse(expression, "`$this` before every property is set");
                }
                if self.has_no_this(body, expression) {
                    let message = b"Using $this when not in object context".to_vec();
                    let line = self.line_of(expression);
                    let thrown = self.error_made(b"Error", line, mir::Expression::Text(message))?;

                    return Ok((mir::Expression::Throw(Box::new(thrown), Type::Mixed), Type::Mixed));
                }
                // Only a call of the variable passes the variables its parameters by reference take.
                let by_reference =
                    self.enclosing.closures.get(variable.name).is_some_and(|taken| taken.contains(&true));
                if by_reference && !std::mem::take(&mut self.enclosing.calling) && self.script {
                    return self.refuse(expression, lambda::BY_REFERENCE_VALUE);
                }
                let quiet = std::mem::take(&mut self.enclosing.quiet);
                let global = body.globals.contains(variable.name);
                let set = self.dynamic() || body.set.contains(variable.name) || global;
                if let Some(&holder) = body.shared.get(variable.name)
                    && set
                {
                    let held = vec![mir::Expression::Local(holder)];
                    let read = mir::Expression::Runtime("sharp_shared_get", Type::Mixed, held);
                    return Ok((read, mir::Type::Mixed));
                }
                if self.is_unsettled(variable.name)
                    && let Some(&local) = body.names.get(variable.name)
                {
                    // A read with no name gives null and no warning.
                    let name = if quiet && self.script { &b""[..] } else { variable.name };
                    return Ok((self.unsettled_read(expression, name, local), mir::Type::Mixed));
                }
                let found = body.names.get(variable.name).filter(|_| set);
                match found.and_then(|local| Some((*local, *body.locals.get(local.0)?))) {
                    Some((local, _)) if self.interpreted() || global => {
                        Ok((self.script_read(expression, variable.name, local, quiet), mir::Type::Mixed))
                    }
                    // A function of a text that runs code holds every variable it may be given, set or not.
                    Some((local, mir::Type::Mixed))
                        if self.script && !body.set.contains(variable.name) && (!quiet || self.interpreted()) =>
                    {
                        body.starts_unset.push(local);
                        Ok((self.script_read(expression, variable.name, local, quiet), mir::Type::Mixed))
                    }
                    Some((local, kind)) => Ok((mir::Expression::Local(local), kind)),
                    // The code that runs a text may hold the variable.
                    None if self.dynamic() => {
                        let local = self.store(body, expression, variable.name, (mir::Type::Mixed, None))?;
                        // A function of a text is compiled apart from its script, which reads no local quietly.
                        if !self.script || quiet && !self.interpreted() {
                            return Ok((mir::Expression::Local(local), mir::Type::Mixed));
                        }
                        body.set.remove(variable.name);
                        body.starts_unset.push(local);
                        Ok((self.script_read(expression, variable.name, local, quiet), mir::Type::Mixed))
                    }
                    None if !self.script => self.unsettle(expression, variable.name),
                    None => self.refuse(expression, "A variable that may not be set"),
                }
            }
            Expression::UnaryPrefix(unary) => match unary.operator {
                UnaryPrefixOperator::Not(_) => {
                    let value = self.truth(body, unary.operand)?;
                    Ok((mir::Expression::Unary(mir::Unary::Not, Box::new(value)), Type::Bool))
                }
                UnaryPrefixOperator::Negation(_) => {
                    let (value, kind) = self.value(body, unary.operand)?;
                    let operator = match kind {
                        Type::Int if matches!(value, mir::Expression::Int(held) if held != i64::MIN) => {
                            mir::Unary::NegateInt
                        }
                        Type::Float => mir::Unary::NegateFloat,
                        // PHP multiplies a value of any type by -1.
                        _ => {
                            let by = (mir::Expression::Int(-1), Type::Int);
                            return self.mixed(expression, MixedOperator::Multiply, (value, kind), by);
                        }
                    };
                    Ok((mir::Expression::Unary(operator, Box::new(value)), kind))
                }
                UnaryPrefixOperator::IntCast(..) | UnaryPrefixOperator::IntegerCast(..) => {
                    self.cast(body, unary.operand, Type::Int)
                }
                UnaryPrefixOperator::StringCast(..) => self.cast(body, unary.operand, Type::Text),
                UnaryPrefixOperator::ArrayCast(..) => self.array_cast(body, unary.operand),
                UnaryPrefixOperator::ObjectCast(..) => self.object_cast(body, unary.operand),
                UnaryPrefixOperator::BinaryCast(..) => self.cast(body, unary.operand, Type::Text),
                UnaryPrefixOperator::ErrorControl(_) => self.silenced_value(body, unary.operand),
                UnaryPrefixOperator::BitwiseNot(_) if !self.script => {
                    let value = self.value(body, unary.operand)?;
                    self.bitwise_not(expression, value)
                }
                UnaryPrefixOperator::FloatCast(..) | UnaryPrefixOperator::DoubleCast(..) => {
                    self.cast(body, unary.operand, Type::Float)
                }
                UnaryPrefixOperator::BoolCast(..) | UnaryPrefixOperator::BooleanCast(..) => {
                    Ok((self.truth(body, unary.operand)?, Type::Bool))
                }
                UnaryPrefixOperator::PreIncrement(_) | UnaryPrefixOperator::PreDecrement(_) => {
                    self.stepped(body, expression, unary.operand, true)
                }
                // `(void)` runs the call and gives nothing.
                UnaryPrefixOperator::VoidCast(..) => {
                    let value = mir::Statement::Evaluate(self.value(body, unary.operand)?.0);
                    let none = Box::new(mir::Expression::Null(Type::Mixed));

                    Ok((mir::Expression::Around(vec![value], none, Vec::new()), Type::Mixed))
                }
                _ if self.script => self.loose_unary(body, expression, unary),
                UnaryPrefixOperator::Plus(_) => {
                    let (value, kind) = self.value(body, unary.operand)?;
                    if matches!(kind, Type::Int | Type::Float) {
                        return Ok((value, kind));
                    }
                    // A value of any other type is multiplied by 1, as a minus multiplies by -1.
                    let by = (mir::Expression::Int(1), Type::Int);

                    self.mixed(expression, MixedOperator::Multiply, (value, kind), by)
                }
                _ => self.refuse(expression, "This operator"),
            },
            Expression::UnaryPostfix(unary) => self.stepped(body, expression, unary.operand, false),
            Expression::Binary(binary) => self.binary(body, binary),
            Expression::Construct(Construct::Empty(empty)) => self.empty(body, empty.value),
            Expression::Throw(throw) => self.thrown(body, throw.exception),
            Expression::Clone(clone) if !self.script => self.copied(body, clone.object),
            Expression::Conditional(ternary) => {
                let Some(then) = ternary.then else {
                    return self.elvis(body, ternary.condition, ternary.r#else);
                };
                let condition = self.truth(body, ternary.condition)?;
                let (mut then, left) = self.value(body, then)?;
                let (mut otherwise, right) = self.value(body, ternary.r#else)?;
                // Two branches of different types, or objects of any two classes, give a value of any type.
                let mut kind = left;
                if left != right || left == Type::Object {
                    then = boxed(left, then);
                    otherwise = boxed(right, otherwise);
                    kind = Type::Mixed;
                }

                Ok((mir::Expression::Conditional(Box::new(condition), Box::new(then), Box::new(otherwise)), kind))
            }
            Expression::Call(Call::Function(call)) => match self.free_call(body, expression, call)? {
                Some((call, Some(kind))) => Ok((call, kind.0)),
                Some((call, None)) => Ok((nothing(call), Type::Mixed)),
                None => self.function_call(body, expression, call),
            },
            Expression::Call(Call::Method(_) | Call::NullSafeMethod(_) | Call::StaticMethod(_)) => {
                match self.call(body, expression)? {
                    (call, Some(kind)) => Ok((call, kind.0)),
                    (call, None) => Ok((nothing(call), Type::Mixed)),
                }
            }
            Expression::Instantiation(new) => self.instantiation(body, expression, new),
            Expression::PartialApplication(partial) => self.callable(body, expression, partial),
            Expression::Pipe(pipe) => self.piped(body, pipe),
            Expression::AnonymousClass(node) => self.anonymous_object(body, expression, node),
            Expression::Clone(clone) if self.script => Ok((self.cloned(body, expression, clone)?, Type::Mixed)),
            Expression::Match(found) => self.matched(body, found),
            Expression::CompositeString(string) => self.interpolated(body, expression, string),
            Expression::Yield(yielded) if self.script || body.suspends => self.yielded(body, yielded),
            // The key of `$a[k]` inside a string, where a name stands for its own text.
            Expression::Identifier(name) => Ok((mir::Expression::Text(name.value().to_vec()), Type::Text)),
            Expression::Closure(_) | Expression::ArrowFunction(_) => self.lambda_value(body, expression),
            Expression::ConstantAccess(constant) => Ok(self.bare_constant(constant)),
            Expression::Access(Access::ClassConstant(access)) if computed::asks_class_of_value(access) => {
                self.class_of_value(body, expression, access.class)
            }
            Expression::Access(Access::ClassConstant(access))
                if !self.script && computed::held_by_value(access.class) =>
            {
                self.constant_of_value(body, expression, access)
            }
            Expression::Access(Access::ClassConstant(access)) => match self.scope_class(access) {
                Some(named) => Ok((named, Type::Mixed)),
                None => match self.missing_holder(access)? {
                    Some(thrown) => Ok((thrown, Type::Mixed)),
                    None => self.class_constant(body, expression, access),
                },
            },
            Expression::Access(Access::NullSafeProperty(access)) => self.safe_read(body, access),
            Expression::Access(access) => {
                if let Some(read) = self.foreign_static_read(body, access)? {
                    return Ok(read);
                }
                if let Some(read) = self.loose_read(body, access)? {
                    return Ok(read);
                }
                if let Some(read) = self.any_read(body, access)? {
                    return Ok(read);
                }
                if let Some(read) = self.case_read(body, access)? {
                    return Ok(read);
                }
                if let Some(read) = self.child_property_read(body, access)? {
                    return Ok(read);
                }
                let (object, class, index, property) = self.property(body, access)?;
                if body.unset.contains(&index) {
                    return self.refuse(expression, "A property read before it is set");
                }

                Ok((self.field_read(body, object, (class, index), &property, expression)?, property.kind.0))
            }
            _ => self.refuse(expression, "This expression"),
        }
    }

    /// A call of a method on an object or on a class, and what it gives.
    fn call(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
    ) -> Result<(mir::Expression, Option<Kind>), Unsupported> {
        let discarded = std::mem::take(&mut self.discarded);
        let reference = std::mem::take(&mut self.reference_call);
        if let Expression::Call(Call::StaticMethod(call)) = expression
            && computed::held_by_value(call.class)
        {
            return Ok((self.computed_static_call(body, expression, call)?, Some((Type::Mixed, None))));
        }
        if let Expression::Call(Call::StaticMethod(call)) = expression
            && let Some(made) = self.closure_made(body, call)?
        {
            return Ok((made, Some((Type::Mixed, None))));
        }
        if let Expression::Call(Call::Method(call)) = expression
            && let Some(made) = self.closure_method(body, call)?
        {
            return Ok((made, Some((Type::Mixed, None))));
        }
        if let Some(called) = self.foreign_static(body, expression)? {
            return Ok(called);
        }
        if let Expression::Call(Call::StaticMethod(call)) = expression
            && let Some(thrown) = self.missing(call.class)?
        {
            return Ok((thrown, Some((Type::Mixed, None))));
        }
        // `parent::` runs the parent's method on this object, whatever the object's class declares.
        let mut above = false;
        let (receiver, class, selector, list) = match expression {
            Expression::Call(Call::Method(call)) => {
                if expressions::short_circuits(call.object) && !body.held.contains_key(&assign::place_of(call.object)) {
                    return self.chained(body, expression, call);
                }
                let (object, class) = match self.receiver(body, call.object)? {
                    (object, Some(class)) => (object, class),
                    (object, None) => return self.named(body, object, &call.method, &call.argument_list),
                };
                (Some(object), class, &call.method, &call.argument_list)
            }
            // An object is never null, so only a value of any type has its `?->` to test.
            Expression::Call(Call::NullSafeMethod(call)) => match self.receiver(body, call.object)? {
                (object, Some(class)) => (Some(object), class, &call.method, &call.argument_list),
                (object, None) => return self.safe_named(body, object, call),
            },
            Expression::Call(Call::StaticMethod(call)) => {
                let written = self.written_above(call.class);
                if written.is_none()
                    && let Some(made) = self.built_in_static(body, call)?
                {
                    return Ok((made, Some((Type::Mixed, None))));
                }
                above = written.is_some();
                let class = match call.class {
                    Expression::Parent(_) => {
                        above = true;
                        match self.parent_of(self.class)? {
                            Some(parent) => parent,
                            None => return self.refuse(expression, "`parent` in a class with none"),
                        }
                    }
                    named => match written {
                        Some(written) => written,
                        None => self.class_of_name(named)?,
                    },
                };
                (None, class, &call.method, &call.argument_list)
            }
            _ => return self.refuse(expression, "This call"),
        };
        let ClassLikeMemberSelector::Identifier(name) = selector else {
            return match receiver {
                Some(object) => self.named(body, boxed(Type::Object, object), selector, list),
                None => {
                    let called = self.computed_self_call(body, expression, class, selector, list)?;

                    Ok((called, Some((Type::Mixed, None))))
                }
            };
        };
        if receiver.is_none() && name.value.eq_ignore_ascii_case(b"cases") && !self.cases_of(class).is_empty() {
            let id = self.use_class(class)?;
            let cases = (0..self.cases_of(class).len())
                .map(|index| mir::Item::Next(boxed(Type::Object, mir::Expression::Case(id, index))))
                .collect();
            return Ok((mir::Expression::ArrayOf(cases), Some((Type::Array, None))));
        }
        if receiver.is_none()
            && let Some(found) = self.backed_case(body, expression, class, name.value, list.arguments.as_slice())?
        {
            return Ok(found);
        }
        // A method the caller cannot reach goes to `__call` or `__callStatic`, as one the class lacks does.
        let reached = self.method_of(class, name.value).filter(|(held, method)| self.reaches(*held, method));
        let magic = match reached {
            Some(_) => None,
            None => self.magic(body, class, receiver.is_some()),
        };
        let mut receiver = receiver;
        let mut called = name.value;
        let found = match magic {
            Some((this, name, found)) => {
                called = name;
                if this {
                    receiver = Some(mir::Expression::Local(body.this()));
                }
                Some(found)
            }
            None => self.method_of(class, name.value),
        };
        let Some((mut held, mut method)) = found else {
            return match receiver {
                // An object of an interface may have any method its own class declares, as after `instanceof`.
                Some(object) if self.declared_below(body, &object, class, name.value) || self.is_interface(class) => {
                    self.named(body, boxed(Type::Object, object), selector, list)
                }
                _ => self.refuse(expression, "A call of a method the class does not declare"),
            };
        };
        // An override may take more parameters than the method of its parent, so a call with more arguments goes to
        // the method of the object's own class, by its name.
        if let Some(object) = &receiver
            && magic.is_none()
            && self.widened(class, name.value, method, list.arguments.as_slice())
        {
            return self.named(body, boxed(Type::Object, object.clone()), selector, list);
        }
        let is_private = |method: &Method<'_>| method.modifiers.iter().any(|m| matches!(m, Modifier::Private(_)));
        // A private method of the class being written is the one its own methods call.
        if receiver.is_some()
            && let Some(own) = self.find_method(self.class, called).filter(|own| is_private(own))
            && self.closure(class).contains(&self.class)
        {
            (held, method) = (self.class, own);
        }
        let is_static = method.modifiers.iter().any(Modifier::is_static);
        // A static method called on an object runs for the object's class. `$this` is of the class `static` names.
        let mut on_this = false;
        if is_static && let Some(object) = &receiver {
            if !matches!(object, mir::Expression::Local(local) if *local == body.this()) {
                let object = boxed(Type::Object, object.clone());
                return self.named(body, object, selector, list);
            }
            (receiver, on_this) = (None, true);
            if !is_private(method)
                && let Some(declared_again) = self.method_of(self.class_named_by_static(), called)
            {
                (held, method) = declared_again;
            }
        }
        // `parent::` and `self::` call an instance method on this object.
        if receiver.is_none() && !is_static && body.names.contains_key(b"$this".as_slice()) {
            // A class this one extends, called by its name, runs its method on this object as `parent::` does.
            if !above
                && !matches!(expression, Expression::Call(Call::StaticMethod(call)) if matches!(call.class, Expression::Self_(_)))
            {
                if class != self.class && self.closure(self.class).contains(&class) {
                    above = true;
                } else if class != self.class {
                    return self.refuse(expression, "A call of an instance method by its class");
                }
            }
            receiver = Some(mir::Expression::Local(body.this()));
        }
        if is_static == receiver.is_some() {
            return self.refuse(expression, "A call of a static method on an object, or the reverse");
        }
        if !self.reaches(held, method) {
            return self.refuse(expression, "A method PHP lets no other class call");
        }
        let (parameters, returns) = self.signature(held, method)?;
        let from = body.back.len();
        let (arguments, told) = match magic {
            Some(_) => (self.packed(body, expression, name.value, list.arguments.as_slice(), &parameters)?, None),
            None => self.passed(body, expression, list.arguments.as_slice(), &parameters, Some((held, method)))?,
        };
        // `self::`, `parent::`, `static::` and `$this` pass on the class `static` names, and a call by a class's name or
        // on another object starts from that class.
        let forwards = match expression {
            Expression::Call(Call::StaticMethod(call)) => above || !matches!(call.class, Expression::Identifier(_)),
            // A static method holds no `$this`, so its first local is a variable like any other.
            _ => {
                on_this
                    || matches!(receiver, Some(mir::Expression::Local(local)) if body.names.get(b"$this".as_slice()) == Some(&local))
            }
        };
        let by_object = receiver.is_some()
            && !above
            && !is_private(method)
            && (self.is_interface(held)
                || method.is_abstract()
                || self.overridden(class, called)
                // An object of a class below runs the method written for its own class.
                || (self.extended(class) && self.uses_static(held, called, &mut Vec::new())));
        // A method called on `$this` while a property is unset must not read `$this`, or it could read that property.
        let constructs = above && called.eq_ignore_ascii_case(CONSTRUCTOR);
        // A parent constructor that keeps `$this` to itself reaches only the parent's properties, which it sets.
        let kept = constructs && {
            let id = self.use_class(held)?;
            !(hands_out_this(Node::Method(method)) || scope::runs_text(Node::Method(method)))
                || body.unset.iter().all(|index| *index < self.used[id.0].properties.len())
        };
        if matches!(receiver, Some(mir::Expression::Local(local)) if local == body.this())
            && !body.unset.is_empty()
            && !kept
            && (by_object || reads_this(Node::Method(method)) || scope::runs_text(Node::Method(method)))
        {
            let settled = self.settled_by(body, class, called, discarded)?;
            let Some(settled) = settled else {
                return self.refuse(expression, "A call before every property is set");
            };
            body.unset.retain(|index| !settled.contains(index));
        }
        let arguments: Vec<mir::Expression> = receiver.into_iter().chain(arguments).collect();
        if by_object && reference && method.ampersand.is_some() {
            return self.refuse(expression, "A reference returned through an interface or an override");
        }
        if !above
            && !forwards
            && let Some(call) = self.thrown_call(held, called, &arguments, returns)
        {
            return Ok((after(told, Self::written_back(body, from, call)), returns));
        }
        if by_object {
            let slot = self.slot_of(held, called);
            let call = mir::Expression::Invoke(slot, returns.map(|kind| kind.0), arguments);
            return Ok((after(told, Self::written_back(body, from, call)), returns));
        }
        if method.is_abstract() || matches!(method.body, MethodBody::Abstract(_)) {
            let thrown = self.abstract_called(held, called)?;

            return Ok((thrown, Some((Type::Mixed, None))));
        }
        // A parent constructor called on this object sets the parent's own properties.
        if constructs {
            let set = self.use_class(held)?;
            let count = self.used[set.0].properties.len();
            body.unset.retain(|index| *index >= count);
        }
        let bound = if forwards { self.class_named_by_static() } else { class };
        if reference && method.ampersand.is_some() {
            if self.uses_static(held, called, &mut Vec::new()) {
                return self.refuse(expression, "A reference returned by a method that names `static`");
            }
            let word = [REFERENCED, called].concat();
            let function = self.function_bound(held, &word, held);
            let call = mir::Expression::Call(function, arguments);

            return Ok((after(told, Self::written_back(body, from, call)), Some((Type::Object, None))));
        }
        let function = self.function_bound(held, called, bound);
        // A `static` return is of the class the method was called on.
        // An override returns what the method above it does, which may be a value of any type.
        let narrowed = returns_static(method) && returns.is_some_and(|(kind, _)| kind == Type::Object);
        let returns = if narrowed { Some((Type::Object, Some(bound))) } else { returns };

        Ok((after(told, Self::written_back(body, from, mir::Expression::Call(function, arguments))), returns))
    }

    /// Whether the class being written may call the method that `held` declares.
    fn reaches(&self, held: usize, method: &Method<'_>) -> bool {
        let hidden = |m: &Modifier<'_>| matches!(m, Modifier::Private(_) | Modifier::Protected(_));

        !method.modifiers.iter().any(hidden)
            || self.closure(self.class).contains(&held)
            || self.closure(held).contains(&self.class)
    }

    /// The method PHP runs for a call the class does not take, its name, and whether it runs on `$this`, which a call
    /// by a class of the caller's own inside an object does.
    fn magic(
        &self,
        body: &Body,
        class: usize,
        object: bool,
    ) -> Option<(bool, &'static [u8], (usize, &'program Method<'program>))> {
        let this = !object
            && body.names.contains_key(b"$this".as_slice())
            && self.closure(self.class).contains(&class)
            && self.method_of(class, b"__call").is_some();
        let name: &'static [u8] = if object || this { b"__call" } else { b"__callStatic" };

        Some((this, name, self.method_of(class, name)?))
    }

    /// The arguments of `__call` and `__callStatic`: the name the call wrote, then an array of its arguments.
    fn packed(
        &mut self,
        body: &mut Body,
        node: &Expression<'_>,
        name: &[u8],
        arguments: &[Argument<'_>],
        parameters: &[Kind],
    ) -> Result<Vec<mir::Expression>, Unsupported> {
        let [called, passed] = parameters else {
            return self.refuse(node, "A `__call` that does not take a name and an array");
        };
        let items = self
            .arguments(arguments)?
            .into_iter()
            .map(|argument| Ok(mir::Item::Next(self.value_of(body, argument, Type::Mixed)?)))
            .collect::<Result<_, _>>()?;
        let given = |value, found: Type, wanted: Type| if wanted == Type::Mixed { boxed(found, value) } else { value };

        Ok(vec![
            given(mir::Expression::Text(name.to_vec()), Type::Text, called.0),
            given(mir::Expression::ArrayOf(items), Type::Array, passed.0),
        ])
    }

    /// Whether a call passes more arguments than the method takes, and a class below its class declares the method with
    /// parameters for them, none of which takes its argument by reference.
    fn widened(&self, class: usize, name: &[u8], method: &Method<'_>, arguments: &[Argument<'_>]) -> bool {
        let taken = method.parameter_list.parameters.len();
        if arguments.len() <= taken || parameters::spreads(arguments) {
            return false;
        }
        let declares = |below: usize| self.find_method(below, name).filter(|found| !std::ptr::eq(*found, method));
        let mut wider = false;
        for below in self.below(class) {
            let Some(found) = declares(below) else {
                continue;
            };
            let list = &found.parameter_list.parameters;
            if list.iter().skip(taken).take(arguments.len() - taken).any(|parameter| parameter.ampersand.is_some()) {
                return false;
            }
            wider |= list.len() > taken;
        }

        wider
    }

    /// Whether some class extends this one.
    fn extended(&self, declared: usize) -> bool {
        self.below(declared).into_iter().any(|below| below != declared)
    }

    /// The arguments of a call, then the default of each parameter the call leaves out.
    fn passed(
        &mut self,
        body: &mut Body,
        node: &Expression<'_>,
        arguments: &[Argument<'_>],
        parameters: &[Kind],
        method: Option<(usize, &Method<'_>)>,
    ) -> Result<(Vec<mir::Expression>, Option<mir::Expression>), Unsupported> {
        let counts = method.is_some_and(|(_, method)| self.counts(method.name.value));
        let last = method
            .and_then(|(_, method)| method.parameter_list.parameters.iter().nth(parameters.len().checked_sub(1)?));
        // A function that reads its arguments is told what a spread gives past its parameters too.
        if let Some((class, method)) = method
            && parameters::spreads(
                &arguments[..match last {
                    Some(last) if last.ellipsis.is_some() => arguments.len().min(parameters.len() - 1),
                    _ => arguments.len(),
                }],
            )
        {
            let of = self.method_written(class, method);
            let text = self.declaring(class, method.name.value).map_or(class, |(text, _)| text);
            let taken = &method.parameter_list;

            return self.spread_passed(body, taken, parameters, &of, (class, text), arguments, counts);
        }
        if method.is_none() && parameters::spreads(arguments) {
            // A class with no constructor takes none of them.
            let given = self.spread_arguments(body, arguments)?;
            let before = vec![mir::Statement::Evaluate(given)];
            let before = mir::Expression::Around(before, Box::new(mir::Expression::Bool(true)), Vec::new());

            return Ok((Vec::new(), Some(before)));
        }
        if let Some(last) = last.filter(|last| last.ellipsis.is_some())
            && let Some((class, method)) = method
        {
            let fixed = parameters.len() - 1;
            let (first, rest) = arguments.split_at(arguments.len().min(fixed));
            let taken = |name: &[u8]| {
                method
                    .parameter_list
                    .parameters
                    .iter()
                    .take(fixed)
                    .any(|parameter| parameter.variable.name.strip_prefix(b"$") == Some(name))
            };
            if rest.iter().any(|argument| matches!(argument, Argument::Named(one) if taken(one.name.value))) {
                return self.refuse(node, "A named argument that comes after the variadic parameter's place");
            }
            let (mut values, held) = self.passed(body, node, first, &parameters[..fixed], Some((class, method)))?;
            let of = self.method_written(class, method);
            let text = self.declaring(class, method.name.value).map_or(class, |(text, _)| text);
            let rest =
                self.variadic(body, last, rest, (class, text), |position| told_argument(&of, last, fixed + position))?;
            values.push(rest);
            let told = if counts {
                let kinds: Vec<_> = parameters.iter().map(|kind| kind.0).collect();
                // What the call gives a fixed parameter is what it writes there, until it reaches the variadic one.
                Some(self.telling(body, &mut values, &kinds, first.len(), &[], true)?)
            } else {
                None
            };

            // The fixed parameters' values are worked out where the call says them, before the whole call says its own.
            let told = match (held, told) {
                (Some(held), Some(told)) => Some(mir::Expression::Then(Box::new(held), Box::new(told))),
                (_, told) => told,
            };

            return Ok((values, told));
        }
        let past = if counts { arguments.get(parameters.len()..).unwrap_or_default() } else { &[] };
        let arguments = self.without_unread(body, &arguments[..arguments.len() - past.len()], parameters.len());
        let declared = method.map(|(_, method)| &method.parameter_list);
        let (arguments, hoisted) = self.placed(node, declared, parameters.len(), arguments)?;
        let given = arguments.iter().rposition(Option::is_some).map_or(0, |last| last + 1);
        let mut values = Vec::with_capacity(parameters.len());
        for (position, (argument, kind)) in arguments.into_iter().zip(parameters).enumerate() {
            let parameter = method.and_then(|(_, method)| method.parameter_list.parameters.iter().nth(position));
            let referenced = parameter.filter(|parameter| parameter.ampersand.is_some());
            if let Some(argument) = argument {
                let told = method.zip(parameter).map(|((class, method), parameter)| {
                    told_argument(&self.method_written(class, method), parameter, position)
                });
                let told = told.as_deref().unwrap_or(UNTOLD);
                values.push(match referenced {
                    Some(parameter) => {
                        let kept = method.is_some_and(|(class, method)| {
                            self.keeps(self.reached_methods(class, method.name.value), position)
                        });
                        self.referenced_argument(body, parameter, argument, kept, told)?
                    }
                    None => self.value_as(body, argument, *kind, told)?,
                });
                continue;
            }
            let default = parameter.and_then(|parameter| Some(parameter.default_value.as_ref()?.value));
            let (Some((class, method)), Some(default)) = (method, default) else {
                return self.refuse(node, "A call with fewer arguments than parameters");
            };
            // The default reads the names of the method's own class.
            let text = self.declaring(class, method.name.value).map_or(class, |(text, _)| text);
            let outer = self.enter((class, text));
            let value = match referenced {
                Some(parameter) => self.kind(parameter, parameter.hint.as_ref()).and_then(|element| {
                    let value = self.standing(default, element)?;
                    Ok(Self::referenced_default(value, element.0))
                }),
                None => self.standing(default, *kind),
            };
            self.enter(outer);
            values.push(value?);
        }
        if !hoisted.is_empty() {
            let referenced = |position: usize| {
                method.is_some_and(|(_, method)| {
                    method.parameter_list.parameters.iter().nth(position).is_some_and(|one| one.ampersand.is_some())
                })
            };
            self.hoisted(body, node, &mut values, &hoisted, parameters, referenced)?;
        }
        let told = if counts {
            let kinds: Vec<_> = parameters.iter().map(|kind| kind.0).collect();
            Some(self.telling(body, &mut values, &kinds, given + past.len(), past, false)?)
        } else {
            None
        };

        Ok((values, told))
    }

    fn instantiation(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        new: &Instantiation<'_>,
    ) -> Result<Value, Unsupported> {
        if let Some(made) = self.built_in_new(body, new)? {
            return Ok(made);
        }
        if let Some(called) = self.foreign_new(body, new)? {
            return Ok(called);
        }
        if self.stubs
            && let Expression::Identifier(class) = new.class
            && self.class_at(class).is_none()
            && let Some(unit) = self.classes.get(self.text).and_then(|declared| self.names.get(declared.unit))
        {
            // The program's own class of that name is found by it while the program runs.
            let named = full_name(unit, class);
            let named = named.strip_prefix(b"\\").unwrap_or(named);
            self.made_by_name.push(named.to_ascii_lowercase());
            (self.runs_text, self.raises, self.reflects) = (true, true, true);
            let class = boxed(Type::Text, mir::Expression::Text(named.to_vec()));
            let made = self.new_of(body, new, class)?;
            let site = mir::Site { file: self.file.to_owned(), line: self.line_of(new) };

            return Ok((mir::Expression::At(site, Box::new(made)), Type::Mixed));
        }
        if let Some(thrown) = self.missing(new.class)? {
            return Ok((thrown, Type::Mixed));
        }
        let class = self.class_of_name(new.class)?;
        if self.stub_of(class).is_some() {
            // The program's own class, which the stub stands for, is found by its name while the program runs.
            (self.runs_text, self.raises, self.reflects) = (true, true, true);
            let class = boxed(Type::Text, mir::Expression::Text(self.shown_class(class)));
            let made = self.new_of(body, new, class)?;
            let site = mir::Site { file: self.file.to_owned(), line: self.line_of(new) };

            return Ok((mir::Expression::At(site, Box::new(made)), Type::Mixed));
        }
        if self.is_abstract(class) {
            // A method written for the abstract class is only reached through an object of a class below, and PHP
            // stops the call that names the abstract class itself.
            if matches!(new.class, Expression::Static(_)) && self.script {
                let name = [self.classes[class].full];

                return self.named_call(body, "sharp_new", &name, &[]);
            }
            if matches!(new.class, Expression::Static(_)) {
                let message = [b"Cannot instantiate abstract class ".as_slice(), self.classes[class].full].concat();
                let message = Box::new(mir::Expression::Text(message));
                let error = Box::new(mir::Expression::Exception(mir::Exception::Error, message));

                let thrown = mir::Expression::Throw(error, Type::Mixed);

                return Ok((self.instance(class, thrown, UNTOLD)?, Type::Object));
            }
            return self.refuse(expression, "An object of an abstract class");
        }
        let written = new.argument_list.as_ref().map_or(&[][..], |list| list.arguments.as_slice());

        self.object_of(body, expression, class, written)
    }

    /// A new object of the class, whose constructor the arguments are passed to.
    fn object_of(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        class: usize,
        written: &[Argument<'_>],
    ) -> Result<Value, Unsupported> {
        let id = self.use_class(class)?;
        let method = self.method_of(class, CONSTRUCTOR);
        let parameters = match method {
            Some((held, method)) => self.signature(held, method)?.0,
            None => Vec::new(),
        };
        let from = body.back.len();
        let (arguments, told) = self.passed(body, expression, written, &parameters, method)?;
        self.made.insert(class);
        let mut name = NEW.to_vec();
        if self.thrown_class(class) {
            name.extend_from_slice(format!(" {} {}", self.line_of(expression), self.file).as_bytes());
        }
        let constructor = self.function_of(class, &name);

        let call = mir::Expression::New(id, constructor, arguments);
        Ok((after(told, Self::written_back(body, from, call)), Type::Object))
    }

    /// A call of one of PHP's functions.
    fn function_call(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        call: &FunctionCall<'_>,
    ) -> Result<Value, Unsupported> {
        let written = call.argument_list.arguments.as_slice();
        // A text's own function, or one a value names, takes named arguments by name. PHP's own take them by their row.
        let declared = |name: &[u8]| self.functions.iter().any(|one| one.name.value.eq_ignore_ascii_case(name));
        let named = parameters::names_one(written)
            && match call.function {
                Expression::Identifier(name) => {
                    self.script && declared(name.value().strip_prefix(b"\\").unwrap_or(name.value()))
                }
                _ => true,
            };
        if parameters::spreads(written) || named {
            let callee = match call.function {
                Expression::Identifier(name) => {
                    let name = name.value().strip_prefix(b"\\").unwrap_or(name.value()).to_vec();
                    boxed(Type::Text, mir::Expression::Text(name))
                }
                computed => self.value_of(body, computed, Type::Mixed)?,
            };
            return Ok((self.spread_call(body, callee, written)?, Type::Mixed));
        }
        let Expression::Identifier(name) = call.function else {
            let arguments = self.arguments(call.argument_list.arguments.as_slice())?;
            if let Expression::Variable(Variable::Direct(callee)) = call.function
                && let Some(references) = self.enclosing.closures.get(callee.name).filter(|taken| taken.contains(&true))
            {
                return self.closure_call(body, call.function, &arguments, &references.clone());
            }

            return self.value_call(body, call.function, &arguments);
        };
        let name = name.value().strip_prefix(b"\\").unwrap_or(name.value()).to_ascii_lowercase();
        if name == b"clone" && !self.script {
            return self.copied_with(body, expression, written);
        }
        // `call_user_func` hands names and spreads on, as the call of the value itself does.
        if name == b"call_user_func"
            && let Some((Argument::Positional(callee), rest)) = written.split_first()
            && rest.iter().any(|argument| !classes::is_plain(argument))
        {
            let callee = self.value_of(body, callee.value, Type::Mixed)?;
            return Ok((self.spread_call(body, callee, rest)?, Type::Mixed));
        }
        let arguments = match written {
            // `assert` is no function of the library's, so what it names its second argument stands here.
            [Argument::Positional(holds), Argument::Named(told)]
                if name == b"assert" && holds.ellipsis.is_none() && told.name.value == b"description" =>
            {
                vec![holds.value, told.value]
            }
            _ if parameters::names_one(written) => {
                return self.named_library_call(body, expression, &name, written);
            }
            _ => self.arguments(call.argument_list.arguments.as_slice())?,
        };

        self.function_called(body, expression, &name, &arguments)
    }

    /// A call of the function of PHP's with the arguments in the order of its parameters.
    fn function_called(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        name: &[u8],
        arguments: &[&Expression<'_>],
    ) -> Result<Value, Unsupported> {
        if let Some(scope) = body.scope.filter(|_| name == b"extract") {
            return self.extract(body, expression, arguments, scope);
        }
        if !self.script && name == b"extract" {
            return self.extract_variables(body, expression, arguments);
        }
        if !self.scoped && name == b"compact" {
            return self.compact_variables(body, expression, arguments);
        }
        if let ([object, held, value, class], b"sharp_write_property") = (arguments, name) {
            return self.private_written(body, &[object, held, value, class]);
        }
        if self.script && name.eq_ignore_ascii_case(b"get_defined_vars") && arguments.is_empty() {
            return Ok((self.defined_variables(body), Type::Mixed));
        }
        if let Some(called) = self.script_call(body, expression, name, arguments)? {
            return Ok(called);
        }
        // A script calls PHP's functions and the program's by their names.
        if self.script {
            let (written, read) = (self.writes)(name);
            if written != 0 && arguments.len() > written.trailing_zeros() as usize {
                return self.writing_call(body, expression, name, arguments, (written, read), None);
            }
            if written == 0 && writes_argument(name) {
                return self.refuse(expression, "A call of a function that writes its argument");
            }
            let line = self.line_of(expression).to_string();
            let site = [name, self.file.as_bytes(), line.as_bytes()];
            return self.named_call(body, "sharp_call_function", &site, arguments);
        }
        if constant::names_constants(name) {
            return self.constant_call(body, expression, name, arguments);
        }
        if let Some(over) = closures::Over::named(name) {
            return self.over(body, expression, name, arguments, over);
        }
        if let Some(asked) = self.arguments_call(body, expression, name, arguments)? {
            return Ok(asked);
        }
        match (name, arguments) {
            (b"call_user_func", [callee, passed @ ..]) => return self.value_called_with(body, callee, passed),
            (b"sqrt", [argument]) => {
                let value = self.value_of(body, argument, Type::Float)?;
                return Ok((mir::Expression::Unary(mir::Unary::SquareRoot, Box::new(value)), Type::Float));
            }
            // A divisor that may be zero goes to the runtime's, which throws what a package catches.
            (b"intdiv", [lhs, rhs])
                if self.script
                    || matches!(rhs, Expression::Literal(Literal::Integer(divisor)) if divisor.value != Some(0)) =>
            {
                let lhs = Box::new(self.value_of(body, lhs, Type::Int)?);
                let rhs = Box::new(self.value_of(body, rhs, Type::Int)?);
                return Ok((mir::Expression::Binary(mir::Binary::Divide, Type::Int, lhs, rhs), Type::Int));
            }
            // A `ctype_` function of a `string` needs no value of any type.
            (_, [text]) if of_a_string(name).is_some() => {
                let (value, found) = self.value(body, text)?;
                if let (Type::Text, Some(symbol)) = (found, of_a_string(name)) {
                    return Ok((mir::Expression::Given(symbol, Type::Bool, vec![value]), Type::Bool));
                }
            }
            (b"strlen", [text]) => {
                let text = Box::new(self.value_of(body, text, Type::Text)?);
                return Ok((mir::Expression::TextLength(text), Type::Int));
            }
            (b"count", [array, mode]) if !self.script => {
                let value = self.value_of(body, array, Type::Mixed)?;
                let mode = self.value_of(body, mode, Type::Int)?;
                self.offsets(&[b"count"]);
                return Ok((
                    mir::Expression::Runtime("sharp_offset_count_mode", Type::Int, vec![value, mode]),
                    Type::Int,
                ));
            }
            (b"count", [array]) => {
                let (value, found) = self.value(body, array)?;
                if found == Type::Object {
                    return Ok((self.counted(body, array, value)?, Type::Int));
                }
                if found == Type::Mixed && self.asks_entries() {
                    self.offsets(&[b"count"]);
                    return Ok((mir::Expression::Runtime("sharp_offset_count", Type::Int, vec![value]), Type::Int));
                }
                let array = Box::new(self.value_of(body, array, Type::Array)?);
                return Ok((mir::Expression::ArrayCount(array), Type::Int));
            }
            _ => {}
        }
        if let ([value], Some(mask)) = (arguments, type_test(name)) {
            let value = self.value_of(body, value, Type::Mixed)?;
            let arguments = vec![value, mir::Expression::Int(mask)];
            return Ok((mir::Expression::Given("sharp_is_type", Type::Bool, arguments), Type::Bool));
        }
        if name == b"assert" && matches!(arguments.len(), 1 | 2) {
            if !self.script {
                return self.asserted(body, expression, arguments);
            }
            let holds = self.truth(body, arguments[0])?;
            return Ok((mir::Expression::Given("sharp_assert", Type::Bool, vec![holds]), Type::Bool));
        }
        match (name, arguments) {
            // The text of the calls an exception keeps, which no code but PHP's own classes names.
            (b"__sharptracetext", [trace]) => {
                let trace = self.value_of(body, trace, Type::Array)?;
                return Ok((mir::Expression::Runtime("sharp_trace_text", Type::Text, vec![trace]), Type::Text));
            }
            _ => {}
        }
        if let Some(traced) = self.trace_call(body, name, arguments)? {
            return Ok(traced);
        }
        // The functions that take any count of values get them as one array.
        let spread = match name {
            b"max" => Some(("sharp_php_max", Type::Mixed, 0)),
            b"min" => Some(("sharp_php_min", Type::Mixed, 0)),
            b"array_merge" => Some(("sharp_array_merge", Type::Array, 0)),
            b"sprintf" => Some(("sharp_sprintf", Type::Text, 1)),
            _ => None,
        };
        if let Some((symbol, returns, first)) = spread {
            if arguments.len() < first {
                return self.refuse(expression, "A call with fewer arguments than parameters");
            }
            let mut passed = Vec::new();
            for argument in &arguments[..first] {
                passed.push(self.value_of(body, argument, Type::Text)?);
            }
            let rest: Vec<_> = arguments[first..]
                .iter()
                .map(|argument| self.value_of(body, argument, Type::Mixed))
                .collect::<Result<_, _>>()?;
            passed.push(mir::Expression::ArrayOf(rest.into_iter().map(mir::Item::Next).collect()));
            return Ok((mir::Expression::Given(symbol, returns, passed), returns));
        }
        let Some((symbol, parameters, returns)) = builtin(name, arguments.len()) else {
            return self.library_call(body, expression, name, arguments);
        };
        let mut passed = arguments
            .iter()
            .zip(parameters)
            .map(|(argument, kind)| self.value_of(body, argument, *kind))
            .collect::<Result<Vec<_>, _>>()?;
        // `in_array` compares with `==` unless it is told otherwise.
        if name == b"in_array" && passed.len() == 2 {
            passed.push(mir::Expression::Bool(false));
        }

        Ok((mir::Expression::Given(symbol, returns, passed), returns))
    }

    /// A call of a function that writes a variable it is given, which answers a list of what it gives and then each
    /// argument as it left it. An argument it only reads is worked out before any it writes is read, as PHP binds a
    /// reference to the variable and not to its value.
    fn writing_call(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        name: &[u8],
        arguments: &[&Expression<'_>],
        (written, read): (u32, u32),
        row: Option<i64>,
    ) -> Result<Value, Unsupported> {
        // A call gives `null` in the place of a variable only where it names a later argument, so nothing is written.
        let left_out = |place: usize| matches!(arguments.get(place), Some(Expression::Literal(Literal::Null(_))));
        // What a call gives is no variable, so the function writes a value of its own.
        let given = |place: usize| matches!(arguments.get(place), Some(Expression::Call(_)));
        let writes = |place: usize| place < 32 && written & (1 << place) != 0 && !left_out(place) && !given(place);
        // These take the array out of its variable while they change it, so it isn't copied on every call.
        let takes: &[&[u8]] = &[
            b"array_pop",
            b"array_push",
            b"array_shift",
            b"array_splice",
            b"array_unshift",
            b"end",
            b"next",
            b"prev",
            b"reset",
        ];
        // Compiled code names the function by its row, and a script by its name, with where the call is.
        let (symbol, mut passed) = if let Some(number) = row {
            ("sharp_library_row", vec![mir::Expression::Int(number)])
        } else {
            let line = self.line_of(expression).to_string();
            let called = [b"&", name].concat();
            let site = [&called, self.file.as_bytes(), line.as_bytes()];
            ("sharp_call_function", site.iter().map(|part| mir::Expression::Text(part.to_vec())).collect())
        };
        let first = passed.len();
        let mut before = Vec::new();
        // The temporaries that hold what the call read, which let go of it once the call is done, as PHP frees one.
        let mut holders = Vec::new();
        for (place, argument) in arguments.iter().enumerate() {
            if writes(place) {
                passed.push(mir::Expression::Null(Type::Mixed));
                continue;
            }
            let held = body.temporary((Type::Mixed, None));
            before.push(mir::Statement::Set(held, self.value_of(body, argument, Type::Mixed)?));
            passed.push(mir::Expression::Local(held));
            holders.push(held);
        }
        for (place, argument) in arguments.iter().enumerate() {
            if !writes(place) {
                continue;
            }
            if !matches!(argument, Expression::Variable(_) | Expression::Access(_) | Expression::ArrayAccess(_)) {
                return self.refuse(expression, "An argument a function writes that is no variable");
            }
            if read & (1 << place) == 0 {
                continue;
            }
            let mut value = self.value_of(body, argument, Type::Mixed)?;
            if takes.contains(&name)
                && let mir::Expression::Local(local) = value
            {
                let held = mir::Expression::Local(local);
                let array = vec![held.clone(), mir::Expression::Int(ARRAY.cast_signed())];
                let array = mir::Expression::Given("sharp_is_type", Type::Bool, array);
                let moved = mir::Expression::Replace(local, Box::new(mir::Expression::Null(Type::Mixed)));
                value = mir::Expression::Conditional(Box::new(array), Box::new(moved), Box::new(held));
            }
            if let Some(slot) = passed.get_mut(first + place) {
                *slot = value;
            }
        }
        let left = body.temporary((Type::Mixed, None));
        let call = mir::Expression::Runtime(symbol, Type::Mixed, passed);
        before.push(mir::Statement::Set(left, call));
        let entry = |at: usize| {
            let array = mir::Expression::Cast(Type::Array, Box::new(mir::Expression::Local(left)));
            let at = mir::Expression::Int(i64::try_from(at).unwrap_or(i64::MAX));

            mir::Expression::ArrayGet(Box::new(array), Box::new(boxed(Type::Int, at)))
        };
        let mut after = Vec::new();
        for (place, argument) in arguments.iter().enumerate() {
            if writes(place) {
                self.written_to(body, argument, entry(place + 1), &mut after)?;
            }
        }
        for held in holders.into_iter().chain([left]) {
            after.push(mir::Statement::Set(held, mir::Expression::Null(Type::Mixed)));
        }

        Ok((mir::Expression::Around(before, Box::new(entry(0)), after), Type::Mixed))
    }

    /// The call that runs text: an interpreted script shares its scope itself, and a method hands its own over.
    fn text_run(
        &self,
        body: &mut Body,
        node: &Expression<'_>,
        symbol: &'static str,
        arguments: Vec<mir::Expression>,
    ) -> Result<mir::Expression, Unsupported> {
        if self.script {
            return Ok(self.run_from_text(body, symbol, arguments));
        }
        self.in_scope(body, node, symbol, arguments)
    }

    /// A file the program includes while it runs, which the interpreter runs.
    fn included(
        &mut self,
        body: &mut Body,
        node: &Expression<'_>,
        path: &Expression<'_>,
        symbol: &'static str,
        once: bool,
    ) -> Result<Value, Unsupported> {
        let path = self.text_of(body, path)?;
        self.runs_text = true;
        self.evals = true;

        let arguments = vec![path, mir::Expression::Bool(once)];

        Ok((self.text_run(body, node, symbol, arguments)?, Type::Mixed))
    }

    fn array_of<'argument>(
        &mut self,
        body: &mut Body,
        node: &Expression<'_>,
        elements: impl Iterator<Item = &'argument ArrayElement<'argument>>,
    ) -> Result<Value, Unsupported> {
        let items = elements
            .map(|element| {
                Ok(match element {
                    ArrayElement::Value(element) => mir::Item::Next(self.value_of(body, element.value, Type::Mixed)?),
                    ArrayElement::KeyValue(element) => {
                        let key = self.value_of(body, element.key, Type::Mixed)?;
                        mir::Item::At(key, self.value_of(body, element.value, Type::Mixed)?)
                    }
                    ArrayElement::Variadic(element) => {
                        mir::Item::Spread(self.spread_entries(body, element.value, false)?)
                    }
                    ArrayElement::Missing(_) => return self.refuse(node, "An array with a place left empty"),
                })
            })
            .collect::<Result<_, _>>()?;

        Ok((mir::Expression::ArrayOf(items), Type::Array))
    }

    fn cast(&mut self, body: &mut Body, operand: &Expression<'_>, kind: Type) -> Result<Value, Unsupported> {
        match self.value(body, operand)? {
            (value, found) if found == kind => Ok((value, kind)),
            (value, Type::Object) if kind == Type::Text => Ok((self.text_of_object(value), kind)),
            (value, Type::Int) if kind == Type::Float => Ok((mir::Expression::IntToFloat(Box::new(value)), kind)),
            (value, Type::Mixed) => Ok((mir::Expression::Cast(kind, Box::new(value)), kind)),
            // A value of a known type casts as a value of any type does.
            (value, found @ (Type::Int | Type::Float | Type::Bool | Type::Text)) => {
                Ok((mir::Expression::Cast(kind, Box::new(boxed(found, value))), kind))
            }
            _ => self.refuse(operand, "This cast"),
        }
    }

    fn arguments<'argument>(
        &self,
        arguments: &'argument [Argument<'argument>],
    ) -> Result<Vec<&'argument Expression<'argument>>, Unsupported> {
        arguments
            .iter()
            .map(|argument| match argument {
                Argument::Positional(positional) if positional.ellipsis.is_none() => Ok(positional.value),
                _ => self.refuse(argument, "A named or a spread argument"),
            })
            .collect()
    }

    /// The text `.` reads the expression as.
    fn text_of(&mut self, body: &mut Body, expression: &Expression<'_>) -> Result<mir::Expression, Unsupported> {
        let value = self.value(body, expression)?;

        self.as_text(expression, value)
    }

    fn as_text(&mut self, node: &Expression<'_>, value: Value) -> Result<mir::Expression, Unsupported> {
        match value {
            (value, Type::Text) => Ok(value),
            (value, Type::Int) => Ok(mir::Expression::IntToText(Box::new(value))),
            (value, kind @ (Type::Mixed | Type::Float | Type::Bool)) => {
                Ok(mir::Expression::Cast(Type::Text, Box::new(boxed(kind, value))))
            }
            (value, Type::Object) => Ok(self.text_of_object(value)),
            // PHP reads an array in a text as "Array".
            (value, Type::Array) if self.script => {
                Ok(mir::Expression::Cast(Type::Text, Box::new(boxed(Type::Array, value))))
            }
            _ => self.refuse(node, "A value of this type as text"),
        }
    }

    /// What the object's `__toString` gives, which the program then holds, with PHP's `Error` for an object with none.
    fn text_of_object(&mut self, value: mir::Expression) -> mir::Expression {
        if !self.script {
            self.named.insert(b"__tostring".to_vec());
            self.raises = true;
        }

        mir::Expression::Cast(Type::Text, Box::new(boxed(Type::Object, value)))
    }

    fn binary(&mut self, body: &mut Body, binary: &Binary<'_>) -> Result<Value, Unsupported> {
        if binary.operator.is_null_coalesce() {
            let read = if self.script { self.look(body, binary.lhs)? } else { self.quiet_read(body, binary.lhs)? };
            let left = match read {
                Some(left) => left,
                None => self.quiet_value(body, binary.lhs, mir::Type::Mixed)?,
            };
            let right = self.value_of(body, binary.rhs, mir::Type::Mixed)?;
            // The left side runs once, and the right one only where it is null.
            let held = body.temporary((mir::Type::Mixed, None));
            let null = mir::Expression::IsNull(Box::new(mir::Expression::Assign(held, Box::new(left))));
            let taken = mir::Expression::Local(held);

            return Ok((
                mir::Expression::Conditional(Box::new(null), Box::new(right), Box::new(taken)),
                mir::Type::Mixed,
            ));
        }
        if matches!(binary.operator, BinaryOperator::Instanceof(_)) {
            return self.instance_of(body, binary);
        }
        let operator = match binary.operator {
            // What follows `&&` of a class no program loads is never reached, so it is not written.
            BinaryOperator::And(_) | BinaryOperator::LowAnd(_) if self.is_of_nothing(binary.lhs) => {
                return Ok((mir::Expression::Bool(false), Type::Bool));
            }
            BinaryOperator::And(_) | BinaryOperator::Or(_) | BinaryOperator::LowAnd(_) | BinaryOperator::LowOr(_) => {
                let lhs = Box::new(self.truth(body, binary.lhs)?);
                let rhs = Box::new(self.truth(body, binary.rhs)?);
                let joined = if matches!(binary.operator, BinaryOperator::And(_) | BinaryOperator::LowAnd(_)) {
                    mir::Expression::And(lhs, rhs)
                } else {
                    mir::Expression::Or(lhs, rhs)
                };
                return Ok((joined, Type::Bool));
            }
            BinaryOperator::LowXor(_) => return self.other_operator(body, binary),
            BinaryOperator::Spaceship(_) | BinaryOperator::Exponentiation(_) if !self.script => {
                return self.other_operator(body, binary);
            }
            BinaryOperator::StringConcat(_) => {
                let lhs = self.text_of(body, binary.lhs)?;
                let rhs = self.text_of(body, binary.rhs)?;
                return Ok((mir::Expression::Join(vec![lhs, rhs]), Type::Text));
            }
            BinaryOperator::Addition(_) => mir::Binary::Add,
            BinaryOperator::Subtraction(_) => mir::Binary::Subtract,
            BinaryOperator::Multiplication(_) => mir::Binary::Multiply,
            BinaryOperator::Modulo(_) => mir::Binary::Remainder,
            BinaryOperator::Division(_) => mir::Binary::Divide,
            BinaryOperator::Equal(_) | BinaryOperator::Identical(_) => mir::Binary::Equal,
            BinaryOperator::NotEqual(_) | BinaryOperator::NotIdentical(_) => mir::Binary::NotEqual,
            BinaryOperator::LessThan(_) => mir::Binary::Less,
            BinaryOperator::LessThanOrEqual(_) => mir::Binary::LessOrEqual,
            BinaryOperator::GreaterThan(_) => mir::Binary::Greater,
            BinaryOperator::GreaterThanOrEqual(_) => mir::Binary::GreaterOrEqual,
            _ => match operators::bitwise_operator(&binary.operator)
                .or_else(|| operators::binary_of(&binary.operator).filter(|_| self.script))
            {
                Some(operator) => operator,
                None => return self.refuse(binary, "This operator"),
            },
        };
        let lhs = self.value(body, binary.lhs)?;
        let rhs = self.value(body, binary.rhs)?;
        if self.script && operators::loose(operator) {
            return self.loose_operator(binary, operator, lhs, rhs);
        }
        if operators::bitwise_operator(&binary.operator).is_some() {
            return self.bitwise(binary, operator, lhs, rhs);
        }
        if matches!(operator, mir::Binary::Add | mir::Binary::Subtract | mir::Binary::Multiply | mir::Binary::Remainder)
        {
            return self.arithmetic(binary, operator, lhs, rhs);
        }
        if operator == mir::Binary::Divide {
            return self.mixed(binary, MixedOperator::Divide, lhs, rhs);
        }
        let identical = matches!(binary.operator, BinaryOperator::Identical(_) | BinaryOperator::NotIdentical(_));
        let equality = matches!(operator, mir::Binary::Equal | mir::Binary::NotEqual);
        let compiled = match (lhs.1, rhs.1) {
            (Type::Int | Type::Float, Type::Int | Type::Float) => !identical || lhs.1 == rhs.1,
            (Type::Bool, Type::Bool) => equality,
            // `==` compares two `string`s as numbers when both are, and two objects by their properties.
            (Type::Text, Type::Text) | (Type::Object, Type::Object) => equality && identical,
            _ => false,
        };
        if compiled {
            let (lhs, rhs, kind) = self.alike(binary, lhs, rhs)?;

            return Ok((mir::Expression::Binary(operator, kind, Box::new(lhs), Box::new(rhs)), Type::Bool));
        }
        let mixed = match (operator, identical) {
            (mir::Binary::Equal, true) => MixedOperator::Identical,
            (mir::Binary::Equal, false) => MixedOperator::Equal,
            (mir::Binary::NotEqual, true) => MixedOperator::NotIdentical,
            (mir::Binary::NotEqual, false) => MixedOperator::NotEqual,
            (mir::Binary::Less, _) => MixedOperator::Less,
            (mir::Binary::LessOrEqual, _) => MixedOperator::LessOrEqual,
            (mir::Binary::Greater, _) => MixedOperator::Greater,
            _ => MixedOperator::GreaterOrEqual,
        };
        let (compared, _) = self.mixed(binary, mixed, lhs, rhs)?;

        Ok((mir::Expression::Cast(Type::Bool, Box::new(compared)), Type::Bool))
    }
}
