//! What finds a function, a class and a class's methods by name.
//!
//! Compiled code and interpreted code call each other through it. Compiled code declares its own when the program starts, and `eval` and `include` add theirs.

use std::borrow::Cow;
use std::cell::Cell;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::LazyLock;
use std::sync::Once;
use std::sync::OnceLock;
use std::sync::PoisonError;
use std::sync::RwLock;
use std::sync::RwLockReadGuard;
use std::sync::RwLockWriteGuard;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

use crate::DEPRECATION;
use crate::class_constants::CLASS_CONSTANTS;
use crate::class_constants::CLASS_TEXT_CONSTANTS;
use crate::classes::append_iterator;
use crate::classes::array_object;
use crate::classes::caching_iterator;
use crate::classes::date_time;
use crate::classes::directory;
use crate::classes::dom;
use crate::classes::dual_iterator;
use crate::classes::fiber;
use crate::classes::fixed_array;
use crate::classes::hash_context;
use crate::classes::heap;
use crate::classes::intl_calendar;
use crate::classes::intl_date_formatter;
use crate::classes::intl_time_zone;
use crate::classes::linked_list;
use crate::classes::locale;
use crate::classes::object_storage;
use crate::classes::overloaded;
use crate::classes::recursive_iterator;
use crate::classes::reflection_attribute;
use crate::classes::reflection_class;
use crate::classes::reflection_constant;
use crate::classes::reflection_function;
use crate::classes::reflection_method;
use crate::classes::reflection_parameter;
use crate::classes::reflection_property;
use crate::classes::reflection_type;
use crate::classes::sensitive_parameter_value;
use crate::classes::std_class;
use crate::classes::weak_map;
use crate::classes::weak_reference;
use crate::compiled::with_key;
use crate::handlers;
use crate::library::curl;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::text_of;
use crate::shared::Shared;
use crate::value::Key;
use crate::value::Reference;
use crate::value::Table;
use crate::value::Text;
use crate::value::no_object_key;

/// A value of any type as a slot holds it, with its holder.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct Words {
    word: u64,
    tag: u64,
}

impl Words {
    #[must_use]
    pub fn new(value: Mixed) -> Self {
        let [word, tag] = value.into_slot();

        Self { word, tag }
    }

    /// What the place of a property of any type holds until its first write: null, with a word no written null has.
    pub(crate) fn unwritten() -> Self {
        Self { word: 1, tag: Self::new(Mixed::Null).tag }
    }

    /// The words a place of a property holds, as they lie there.
    pub(crate) fn from_slot([word, tag]: [u64; 2]) -> Self {
        Self { word, tag }
    }

    pub(crate) fn into_slot(self) -> [u64; 2] {
        [self.word, self.tag]
    }

    /// Whether these are not [`Words::unwritten`].
    pub(crate) fn is_written(&self) -> bool {
        self.word != 1 || self.tag != Self::unwritten().tag
    }

    /// The words of the object `header` starts.
    pub(crate) fn object(header: *const c_void) -> Self {
        Self { word: header as u64, tag: crate::mixed::OBJECT }
    }

    /// The value, held once more, whose holder stays theirs.
    #[must_use]
    pub fn value(&self) -> Mixed {
        (*self.lent()).clone()
    }

    /// The value these words hold, whose holder stays theirs.
    pub(crate) fn lent(&self) -> std::mem::ManuallyDrop<Mixed> {
        crate::mixed::borrowed(&[self.word, self.tag])
    }

    /// The value, with the holder these words had.
    ///
    /// # Safety
    ///
    /// `Words::new` made these words, or compiled code that holds a value of any type the same way, and nothing took
    /// their holder before.
    #[must_use]
    pub unsafe fn take(self) -> Mixed {
        let slot = [self.word, self.tag];
        let value = crate::mixed::borrowed(&slot);

        std::mem::ManuallyDrop::into_inner(value)
    }
}

/// Runs a declared function. It takes one holder of each argument, and gives one holder of its result. The first
/// argument of an instance method is its object.
pub type Call = unsafe extern "C" fn(context: *const c_void, arguments: *const Words, count: usize) -> Words;

/// A function as it was declared: what runs it, and what it runs with.
#[derive(Clone, Copy)]
struct Callable {
    call: Call,
    context: *const c_void,
}

// SAFETY: a context is what its function reads, which lives as long as the program and is not written after it is
// declared.
unsafe impl Send for Callable {}
// SAFETY: as above.
unsafe impl Sync for Callable {}

/// Who may read a property.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    Public,
    Protected,
    Private,
}

/// A property of a class the interpreter runs.
pub struct Slot {
    pub name: Vec<u8>,
    pub visibility: Visibility,
    pub declared_by: Vec<u8>,
    /// The type it writes, where it may hold nothing, and empty for any other.
    pub written: Vec<u8>,
    pub kind: Kind,
}

/// The values a property's type takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Any,
    Bool,
    Int,
    Float,
    String,
    Array,
    Object,
}

impl Kind {
    /// The value as the property holds it, where its type takes it.
    fn holds(self, value: Mixed) -> Result<Mixed, Mixed> {
        match (self, value) {
            (Kind::Float, Mixed::Int(value)) => Ok(Mixed::Float(value as f64)),
            (Kind::Any, value)
            | (Kind::Bool, value @ Mixed::Bool(_))
            | (Kind::Int, value @ Mixed::Int(_))
            | (Kind::Float, value @ Mixed::Float(_))
            | (Kind::String, value @ Mixed::String(_))
            | (Kind::Array, value @ Mixed::Array(_))
            | (Kind::Object, value @ Mixed::Object(_)) => Ok(value),
            (_, value) => Err(value),
        }
    }

    fn written(self) -> &'static str {
        match self {
            Kind::Any => "mixed",
            Kind::Bool => "bool",
            Kind::Int => "int",
            Kind::Float => "float",
            Kind::String => "string",
            Kind::Array => "array",
            Kind::Object => "object",
        }
    }
}

/// Reads one property of an object, and gives one holder of its value.
pub type Read = unsafe extern "C" fn(object: *const c_void) -> Words;

/// A property as compiled code declares it.
#[repr(C)]
pub struct Field {
    name: Text,
    declared_by: Text,
    visibility: Visibility,
    read: Read,
    written: Text,
    write: Call,
    takes: Text,
    state: State,
    writers: Writers,
    strict: bool,
}

/// Who may write a property, where that is fewer than may read it.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Writers {
    /// Whoever reaches it.
    Readers = 0,
    /// Its class and those below, as `protected(set)`.
    Protected = 1,
    /// Its class alone, as `private(set)`.
    Private = 2,
    /// Nobody after its first write, as `readonly`.
    Once = 3,
}

/// How an object no constructor ran on holds a property.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// Its default, or null where it has no type.
    Held = 0,
    /// Nothing, which a read of it says.
    Checked = 1,
    /// Nothing, which compiled code reads with no check, so it is filled before anything reads it.
    Unchecked = 2,
}

/// An object's class and properties, in PHP's order.
pub struct Shape {
    pub class: Vec<u8>,
    pub properties: Vec<Property>,
}

pub struct Property {
    pub name: Vec<u8>,
    pub visibility: Visibility,
    pub declared_by: Vec<u8>,
    pub value: Mixed,
    /// The type a property that holds nothing yet was declared with, as PHP writes it.
    pub unwritten: Option<Vec<u8>>,
}

struct Declaration {
    name: Vec<u8>,
    declared_by: Vec<u8>,
    visibility: Visibility,
    read: Read,
    /// The type of a property that may hold nothing, as PHP writes it, and empty for any other.
    written: Vec<u8>,
    write: Call,
    /// The class its place holds an object of, and empty for one that holds no object.
    takes: Vec<u8>,
    state: State,
    writers: Writers,
    strict: bool,
}

/// A method as it was declared, and who may call it.
struct Method {
    /// The name as it was declared.
    name: Vec<u8>,
    callable: Callable,
    /// Whether it takes its object first.
    instance: bool,
    visibility: Visibility,
    /// The class that declares it, as that class is named.
    declared_by: Vec<u8>,
}

/// A class constant as it was declared. An enum case is one, as in PHP.
struct Constant {
    visibility: Visibility,
    /// The class that declares it, as that class is named.
    declared_by: Vec<u8>,
    case: bool,
    /// Gives the value, when it is asked for.
    callable: Callable,
}

/// A class's constant as `class_constant` finds it.
pub struct ClassConstant {
    pub visibility: Visibility,
    pub declared_by: Vec<u8>,
    /// Whether it is an enum's case.
    pub case: bool,
    pub value: Mixed,
}

/// What a declared name is: `class_exists` takes an enum for a class, and no interface or trait.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Declares {
    #[default]
    Class,
    Interface,
    Trait,
}

/// A method or a static property as its class declares it, which reflection functions list.
pub struct Member {
    pub name: Vec<u8>,
    pub visibility: Visibility,
    pub declared_by: Vec<u8>,
}

/// A class's methods, abstract ones and the constructor among them, and its static properties, in PHP's order.
struct Listed {
    methods: Vec<Member>,
    statics: Vec<Member>,
}

#[derive(Default)]
struct Class {
    declares: Declares,
    /// The name as the class declares it.
    name: Vec<u8>,
    /// The class it extends, or nothing.
    parent: Vec<u8>,
    above: Vec<Vec<u8>>,
    fields: Vec<Declaration>,
    /// The properties of a class the interpreter runs, whose objects hold each at its place here.
    slots: Vec<Slot>,
    make: Option<Callable>,
    methods: HashMap<Vec<u8>, Method>,
    /// Whether a method runs a hook of one of its properties.
    hooked: bool,
    /// The constants, by their names, which PHP reads in their own case.
    constants: HashMap<Vec<u8>, Constant>,
    /// Whether the interpreter runs it, so its objects are no compiled ones.
    interpreted: bool,
}

/// A compiled declaration of a class: the name it binds, its own key and the key of its parent, all folded.
#[derive(Clone)]
struct Variant {
    name: Vec<u8>,
    key: Vec<u8>,
    parent: Vec<u8>,
}

/// The tables of names, which every call by name reads, so they hash with the fast hasher.
type HashMap<K, V> = hashbrown::HashMap<K, V, foldhash::fast::RandomState>;
type HashSet<K> = hashbrown::HashSet<K, foldhash::fast::RandomState>;

#[derive(Default)]
struct Names {
    functions: HashMap<Vec<u8>, Callable>,
    classes: HashMap<Vec<u8>, Class>,
    /// What [`declare_members`] gave, which only a text's classes have so far. A class is not declared by it.
    members: HashMap<Vec<u8>, Listed>,
    /// The class whose objects hold each table, by the table's address.
    tables: HashMap<usize, Vec<u8>>,
    /// The class each other name `class_alias` gave stands for, both folded.
    aliases: hashbrown::HashMap<Vec<u8>, Vec<u8>, foldhash::fast::RandomState>,
    /// The classes the interpreter runs, whose objects all hold one table, so each object says its class by its place
    /// here.
    interpreted: Vec<Vec<u8>>,
    /// The compiled declarations a statement binds, by the hash of each one's text.
    variants: HashMap<u64, Vec<Variant>>,
    /// The file that declares each class by running, by the class's folded name, until it ran.
    files: HashMap<Vec<u8>, Vec<u8>>,
    /// Every name a declared class or interface is below.
    above: HashSet<Vec<u8>>,
    /// What each compiled function and method takes of a call by name, by its folded `class::method`, with no class
    /// for a function. The first line is its name, and each other one a parameter.
    signatures: HashMap<Vec<u8>, Vec<u8>>,
    /// The traits each class or trait uses itself, by the folded name, as `class_uses` gives them.
    uses: BTreeMap<Vec<u8>, Vec<Vec<u8>>>,
}

/// One of PHP's built-in classes that Rust writes, which every program's names hold from its start.
pub(crate) struct BuiltIn {
    pub(crate) name: &'static [u8],
    /// The table each of its objects holds.
    pub(crate) table: &'static Table,
    pub(crate) make: Call,
    /// Its public methods, each of which takes its object first.
    pub(crate) methods: &'static [(&'static [u8], Call)],
    /// Its public static methods.
    pub(crate) statics: &'static [(&'static [u8], Call)],
}

/// Gives the value of a built-in class's constant, which is what it was declared with.
unsafe extern "C" fn constant_value(context: *const c_void, _: *const Words, _: usize) -> Words {
    Words::new(Mixed::Int(i64::try_from(context.addr()).unwrap_or_default()))
}

unsafe extern "C" fn constant_text(context: *const c_void, _: *const Words, _: usize) -> Words {
    // SAFETY: the constant was declared with its text, which lives as long as the program.
    let value = unsafe { *context.cast::<&str>() };

    Words::new(Mixed::String(Text::new(value.as_bytes().to_vec())))
}

/// PHP's own interfaces that no class of the runtime declares, each with the ones it extends.
const BUILT_IN_INTERFACES: [(&str, &[&str]); 18] = [
    ("ArrayAccess", &[]),
    ("BackedEnum", &["UnitEnum"]),
    ("Countable", &[]),
    ("DateTimeInterface", &[]),
    ("Iterator", &["Traversable"]),
    ("IteratorAggregate", &["Traversable"]),
    ("JsonSerializable", &[]),
    ("OuterIterator", &["Iterator", "Traversable"]),
    ("RecursiveIterator", &["Iterator", "Traversable"]),
    ("Reflector", &["Stringable"]),
    ("SeekableIterator", &["Iterator", "Traversable"]),
    ("Serializable", &[]),
    ("SplObserver", &[]),
    ("SplSubject", &[]),
    ("Stringable", &[]),
    ("Throwable", &["Stringable"]),
    ("Traversable", &[]),
    ("UnitEnum", &[]),
];

/// The names of a program that has just started, which hold PHP's own classes.
fn started() -> RwLock<Names> {
    let mut names = Names::default();
    if let Some(built_ins) = built_ins() {
        (built_ins.classes)(&mut names);
    }

    RwLock::new(names)
}

static NAMES: LazyLock<RwLock<Names>> = LazyLock::new(started);

thread_local! {
    /// The names of the run this thread makes of a text, or none where the program's own stand.
    static RUN: Cell<Option<&'static RwLock<Names>>> = const { Cell::new(None) };
}

/// The names this thread reads and declares.
fn current() -> &'static RwLock<Names> {
    RUN.get().unwrap_or(&NAMES)
}

/// A run of a text whose every declaration stays in names of its own, for as long as it lives.
///
/// Runs of texts that hold one class name do not meet in one table, as the tests of the interpreter, which share a
/// process, would.
pub struct Run {
    outer: Option<&'static RwLock<Names>>,
}

impl Run {
    /// Starts a run on this thread, whose names hold PHP's own classes and nothing else. They live as long as the
    /// process, because what the run gave still names its classes there.
    #[must_use]
    pub fn start() -> Self {
        let own: &'static RwLock<Names> = Box::leak(Box::new(started()));

        Self { outer: RUN.replace(Some(own)) }
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        RUN.set(self.outer);
    }
}

/// What declares the names of the program's own code, which most runs of it never ask for.
static PROGRAM: OnceLock<extern "C" fn()> = OnceLock::new();

thread_local! {
    static DECLARES: Cell<bool> = const { Cell::new(false) };
}

/// Says what declares the names of the program's own code, for the first look at a name to run.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_names(declare: extern "C" fn()) {
    let _ = PROGRAM.set(declare);
}

/// Declares the names of the program's own code, at the first look at a name.
fn declare_program() {
    static DECLARED: Once = Once::new();
    if DECLARED.is_completed() || DECLARES.get() {
        return;
    }
    DECLARED.call_once(|| {
        DECLARES.set(true);
        if let Some(declare) = PROGRAM.get() {
            declare();
        }
        DECLARES.set(false);
    });
}

fn known() -> RwLockReadGuard<'static, Names> {
    declare_program();

    current().read().unwrap_or_else(PoisonError::into_inner)
}

fn changing() -> RwLockWriteGuard<'static, Names> {
    declare_program();

    current().write().unwrap_or_else(PoisonError::into_inner)
}

/// PHP's own classes and functions, which a program links where it can ask for one by name.
pub struct BuiltIns {
    classes: fn(&mut Names),
    date: fn(&Reference) -> Option<Array>,
    functions: fn(),
}

/// What engine/parts.c gives.
#[unsafe(export_name = "sharp_every_built_in")]
static EVERY_BUILT_IN: BuiltIns =
    BuiltIns { classes: declare_built_ins, date: date_time::array, functions: crate::library::declare_all };

unsafe extern "C" {
    safe fn sharp_built_ins() -> *const c_void;
}

fn built_ins() -> Option<&'static BuiltIns> {
    // SAFETY: it gives the static above, or none.
    unsafe { sharp_built_ins().cast::<BuiltIns>().as_ref() }
}

/// The properties of a date of PHP's own classes, or none for any other object.
pub(crate) fn date(object: &Reference) -> Option<Array> {
    built_ins().and_then(|built_ins| (built_ins.date)(object))
}

/// Declares each of PHP's functions by its name, where the program links them.
pub fn declare_library() {
    // The program's own names declare the library's too, so theirs come before the library's lock is held.
    declare_program();
    if let Some(built_ins) = built_ins() {
        (built_ins.functions)();
    }
}

/// What code that knows an object by nothing but its class's name asks of it. A program whose code names no class that
/// way links none of it, and to each question the answer is that there is no such class.
struct NamedClasses {
    fatal: fn(&str, &Mixed) -> Option<String>,
    raise: fn(&[u8], &str) -> bool,
    is_a: fn(&Reference, &[u8]) -> bool,
    class_of: fn(&Reference) -> Option<Vec<u8>>,
    slots: fn(&Reference) -> Option<Shape>,
    reaches: fn(Visibility, &[u8], &[u8]) -> bool,
    answer: fn(&[u8], &Mixed) -> Mixed,
}

/// What engine/parts.c gives.
#[unsafe(export_name = "sharp_every_named_class")]
static EVERY_NAMED_CLASS: NamedClasses = NamedClasses {
    fatal,
    raise: |class, message| made(class, message).is_some_and(throw),
    is_a: is_one_of,
    class_of: declared_class,
    slots: declared_slots,
    reaches: reaches_declared,
    answer: |method, value| invoke_method(method, vec![value.clone()], &class_of(value, b"")),
};

unsafe extern "C" {
    safe fn sharp_named_classes() -> *const c_void;
}

fn named_classes() -> Option<&'static NamedClasses> {
    // SAFETY: it gives the static above, or none.
    unsafe { sharp_named_classes().cast::<NamedClasses>().as_ref() }
}

/// What the method of the object gives, called with nothing from code of the object's own class.
pub(crate) fn answer(method: &[u8], object: &Mixed) -> Mixed {
    named_classes().map_or(Mixed::Null, |asked| (asked.answer)(method, object))
}

fn declare_built_ins(names: &mut Names) {
    for (name, extends) in BUILT_IN_INTERFACES {
        let above = names.listed(&extends.iter().map(|above| above.as_bytes().to_vec()).collect::<Vec<_>>());
        let held = names.classes.entry(folded(name.as_bytes())).or_default();
        held.name = name.as_bytes().to_vec();
        held.declares = Declares::Interface;
        held.above = above;
    }
    for class in [&date_time::CLASS, &date_time::IMMUTABLE_CLASS] {
        names.declare_built_in(class);
        let above = names.listed(&[b"DateTimeInterface".to_vec()]);
        names.classes.entry(folded(class.name)).or_default().above = above;
    }
    names.declare_built_in(&date_time::ZONE_CLASS);
    names.declare_built_in(&date_time::INTERVAL_CLASS);
    names.declare_built_in(&locale::CLASS);
    names.declare_built_in(&intl_time_zone::CLASS);
    names.declare_built_in(&dom::DOCUMENT_CLASS);
    names.declare_built_in(&dom::ELEMENT_CLASS);
    names.declare_built_in(&dom::TEXT_CLASS);
    names.declare_built_in(&dom::LIST_CLASS);
    let above = [b"IteratorAggregate".as_slice(), b"Traversable", b"Countable"].map(<[u8]>::to_vec);
    let above = names.listed(&above);
    names.classes.entry(folded(dom::LIST_CLASS.name)).or_default().above = above;
    names.declare_built_in(&intl_date_formatter::CLASS);
    names.declare_built_in(&intl_calendar::GREGORIAN_CLASS);
    let calendar = names.classes.entry(folded(b"IntlCalendar")).or_default();
    calendar.name = b"IntlCalendar".to_vec();
    let gregorian = names.classes.entry(folded(intl_calendar::GREGORIAN_CLASS.name)).or_default();
    gregorian.parent = folded(b"IntlCalendar");
    names.declare_built_in(&reflection_attribute::CLASS);
    names.declare_built_in(&reflection_class::CLASS);
    names.declare_built_in(&reflection_class::OBJECT_CLASS);
    names.declare_built_in(&reflection_class::ENUM_CLASS);
    names.inherit(reflection_class::OBJECT_CLASS.name, reflection_class::CLASS.name);
    names.inherit(reflection_class::ENUM_CLASS.name, reflection_class::CLASS.name);
    names.declare_built_in(&reflection_constant::CLASS);
    names.declare_built_in(&reflection_constant::UNIT_CLASS);
    names.declare_built_in(&reflection_constant::BACKED_CLASS);
    names.inherit(reflection_constant::UNIT_CLASS.name, reflection_constant::CLASS.name);
    names.inherit(reflection_constant::BACKED_CLASS.name, reflection_constant::UNIT_CLASS.name);
    names.declare_built_in(&reflection_parameter::CLASS);
    names.classes.entry(folded(b"ReflectionType")).or_default().name = b"ReflectionType".to_vec();
    for class in [&reflection_type::CLASS, &reflection_type::UNION_CLASS, &reflection_type::INTERSECTION_CLASS] {
        names.declare_built_in(class);
        names.inherit(class.name, b"ReflectionType");
    }
    names.declare_built_in(&reflection_function::ABSTRACT_CLASS);
    names.declare_built_in(&sensitive_parameter_value::CLASS);
    names.declare_built_in(&hash_context::CLASS);
    names.declare_built_in(&curl::CLASS);
    names.declare_built_in(&reflection_function::CLASS);
    names.inherit(reflection_function::CLASS.name, reflection_function::ABSTRACT_CLASS.name);
    names.declare_built_in(&reflection_property::CLASS);
    let walked: [(&BuiltIn, &[u8]); 2] =
        [(&array_object::OBJECT_CLASS, b"IteratorAggregate"), (&array_object::ITERATOR_CLASS, b"Iterator")];
    for (class, walks) in walked {
        names.declare_built_in(class);
        let above = [walks, b"Traversable", b"ArrayAccess", b"Countable"].map(<[u8]>::to_vec);
        let above = names.listed(&above);
        names.classes.entry(folded(class.name)).or_default().above = above;
    }
    let lists = [&linked_list::LIST_CLASS, &linked_list::STACK_CLASS, &linked_list::QUEUE_CLASS];
    for class in lists {
        names.declare_built_in(class);
        let above = [b"Iterator".as_slice(), b"Traversable", b"ArrayAccess", b"Countable"].map(<[u8]>::to_vec);
        let above = names.listed(&above);
        let held = names.classes.entry(folded(class.name)).or_default();
        held.above = above;
        if class.name != linked_list::LIST_CLASS.name {
            held.parent = folded(linked_list::LIST_CLASS.name);
        }
    }
    names.declare_built_in(&object_storage::CLASS);
    let above = [b"Iterator".as_slice(), b"Traversable", b"ArrayAccess", b"Countable"].map(<[u8]>::to_vec);
    let above = names.listed(&above);
    names.classes.entry(folded(object_storage::CLASS.name)).or_default().above = above;
    names.declare_built_in(&fixed_array::CLASS);
    let above = [b"IteratorAggregate".as_slice(), b"Traversable", b"ArrayAccess", b"Countable", b"JsonSerializable"];
    let above = names.listed(&above.map(<[u8]>::to_vec));
    names.classes.entry(folded(fixed_array::CLASS.name)).or_default().above = above;
    let queue: &[&[u8]] = &[b"Iterator", b"Traversable", b"Countable"];
    let heap: &[&[u8]] = &[b"Iterator", b"Traversable", b"Countable", b"SplHeap"];
    let heaps = [(&heap::MIN_CLASS, heap), (&heap::MAX_CLASS, heap), (&heap::QUEUE_CLASS, queue)];
    for (class, above) in heaps {
        names.declare_built_in(class);
        let above = names.listed(&above.iter().map(|name| name.to_vec()).collect::<Vec<_>>());
        names.classes.entry(folded(class.name)).or_default().above = above;
    }
    let over = [
        &dual_iterator::EACH_CLASS,
        &dual_iterator::FILTERED_CLASS,
        &dual_iterator::LIMITED_CLASS,
        &dual_iterator::INFINITE_CLASS,
        &dual_iterator::UNREWOUND_CLASS,
        &dual_iterator::EMPTY_CLASS,
        &dual_iterator::BRANCHING_CLASS,
        &append_iterator::CLASS,
        &caching_iterator::CLASS,
    ];
    for class in over {
        names.declare_built_in(class);
        let above = [b"Iterator".as_slice(), b"Traversable"].map(<[u8]>::to_vec);
        let above = names.listed(&above);
        names.classes.entry(folded(class.name)).or_default().above = above;
    }
    let recursive = &array_object::RECURSIVE_CLASS;
    names.declare_built_in(recursive);
    for (name, call) in array_object::RECURSIVE_METHODS {
        names.declare_built_in_method(recursive.name, name, call, true);
    }
    let above = [b"Iterator".as_slice(), b"Traversable", b"ArrayAccess", b"Countable", b"RecursiveIterator"];
    let above = names.listed(&above.map(<[u8]>::to_vec));
    let held = names.classes.entry(folded(recursive.name)).or_default();
    held.above = above;
    held.parent = folded(array_object::ITERATOR_CLASS.name);
    names.declare_built_in(&recursive_iterator::CLASS);
    let above = names.listed(&[b"Iterator".to_vec(), b"Traversable".to_vec()]);
    names.classes.entry(folded(recursive_iterator::CLASS.name)).or_default().above = above;
    let branching = &dual_iterator::BRANCHING_CLASS;
    for (name, call) in dual_iterator::BRANCHING_METHODS {
        names.declare_built_in_method(branching.name, name, call, true);
    }
    let above = [b"Iterator".as_slice(), b"Traversable", b"RecursiveIterator"].map(<[u8]>::to_vec);
    let above = names.listed(&above);
    let held = names.classes.entry(folded(branching.name)).or_default();
    held.above = above;
    held.parent = folded(dual_iterator::FILTERED_CLASS.name);
    let files = [
        &directory::INFO_CLASS,
        &directory::DIRECTORY_CLASS,
        &directory::FILESYSTEM_CLASS,
        &directory::RECURSIVE_CLASS,
    ];
    for (place, class) in files.into_iter().enumerate() {
        names.declare_built_in(class);
        // Each has the methods of the ones before it.
        let methods = [
            directory::INFO_METHODS.as_slice(),
            &directory::WALK_METHODS,
            &directory::FILESYSTEM_METHODS,
            &directory::RECURSIVE_METHODS,
        ];
        for (name, call) in methods[..=place].concat() {
            names.declare_built_in_method(class.name, name, call, true);
        }
        let mut above = vec![b"Stringable".to_vec()];
        if place > 0 {
            above.extend([b"Iterator".to_vec(), b"Traversable".to_vec(), b"SeekableIterator".to_vec()]);
        }
        if place == 3 {
            above.push(b"RecursiveIterator".to_vec());
        }
        let above = names.listed(&above);
        let held = names.classes.entry(folded(class.name)).or_default();
        held.above = above;
        if place > 0 {
            held.parent = folded(files[place - 1].name);
        }
    }
    for (name, call) in heap::QUEUE_METHODS {
        names.declare_built_in_method(heap::QUEUE_CLASS.name, name, call, true);
    }
    for (name, call) in linked_list::QUEUE_METHODS {
        names.declare_built_in_method(linked_list::QUEUE_CLASS.name, name, call, true);
    }
    names.declare_built_in(&reflection_method::CLASS);
    names.inherit(reflection_method::CLASS.name, reflection_function::ABSTRACT_CLASS.name);
    names.declare_built_in(&fiber::CLASS);
    names.declare_built_in(&weak_map::CLASS);
    names.declare_built_in(&weak_reference::CLASS);

    names.declare_built_in_constants();
}

/// PHP finds a function, a class and a method without the case of ASCII letters.
fn folded(name: &[u8]) -> Vec<u8> {
    name.to_ascii_lowercase()
}

/// A name folded for one lookup, which takes no memory of its own where the name is as short as names are.
enum Folded {
    Short([u8; 64], usize),
    Long(Vec<u8>),
}

impl Folded {
    fn new(name: &[u8]) -> Self {
        let mut short = [0; 64];
        let Some(held) = short.get_mut(..name.len()) else {
            return Self::Long(folded(name));
        };
        held.copy_from_slice(name);
        held.make_ascii_lowercase();

        Self::Short(short, name.len())
    }
}

impl std::ops::Deref for Folded {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match self {
            Self::Short(held, length) => &held[..*length],
            Self::Long(held) => held,
        }
    }
}

/// Declares a function, which replaces one of the same name.
pub fn declare_function(name: &[u8], call: Call, context: *const c_void) {
    let mut names = changing();
    names.functions.insert(folded(name), Callable { call, context });
}

/// Declares a function a compiled program's files declare outside a class. PHP's own of the same name stays, as the
/// guard in the file of a polyfill would have it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_declare_free_function(name: Text, call: Call, context: *const c_void) {
    declare_library();
    let name = std::mem::ManuallyDrop::new(name);
    let mut names = changing();
    names.functions.entry(folded(&name)).or_insert(Callable { call, context });
}

pub fn declare_class(
    name: &[u8],
    table: *const c_void,
    make: Option<Call>,
    context: *const c_void,
    parent: &[u8],
    above: &[Vec<u8>],
) {
    let mut names = changing();
    // A class of a file that does more than declare gives its text's hash and the file, each after a mark.
    let mut name = name;
    let mut loaded = None;
    if let Some(at) = name.iter().position(|byte| *byte == 2) {
        loaded = Some(name[at + 1..].splitn(2, |byte| *byte == 2));
        name = &name[..at];
    }
    let key = folded(name);
    if let Some(mut loaded) = loaded {
        if let (Some(hash), Some(file)) = (loaded.next().and_then(hex), loaded.next()) {
            let variant = Variant { name: key.clone(), key: key.clone(), parent: Vec::new() };
            names.variants.entry(hash).or_default().push(variant);
            names.files.insert(key.clone(), file.to_vec());
        }
    }
    names.tables.insert(table.addr(), key.clone());
    let above = names.listed(above);
    let parent = names.named(parent);
    // A declaration a statement binds is kept under its whole name, and shows the part before the mark.
    if let Some(at) = name.iter().position(|byte| *byte == 1) {
        let mut marked = name[at + 1..].splitn(2, |byte| *byte == 1);
        let hash = marked.next().unwrap_or_default().split(|byte| *byte == b'.').next().unwrap_or_default();
        if let Some(file) = marked.next() {
            names.files.insert(folded(&name[..at]), file.to_vec());
        }
        let hash = hex(hash);
        name = &name[..at];
        if let Some(hash) = hash {
            let variant = Variant { name: folded(name), key: key.clone(), parent: parent.clone() };
            names.variants.entry(hash).or_default().push(variant);
        }
    }
    let held = names.classes.entry(key).or_default();
    held.above = above;
    held.name = name.to_vec();
    held.parent = parent;
    held.make = make.map(|call| Callable { call, context });
}

fn hex(digits: &[u8]) -> Option<u64> {
    std::str::from_utf8(digits).ok().and_then(|digits| u64::from_str_radix(digits, 16).ok())
}

/// What a `require` in compiled PHP calls, which the interpreter has.
pub type Require = unsafe extern "C" fn(Text, bool, *mut Words, Words, Text, Text) -> Words;

/// The program's `require`, where a class is declared by running its file.
static REQUIRE: OnceLock<Require> = OnceLock::new();

/// Keeps what runs a class's file, which a program with such a class gives when it starts.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_load_files(require: Require) {
    let _ = REQUIRE.set(require);
}

thread_local! {
    /// The class files this thread ran, whose constants and functions it keeps.
    static RAN: RefCell<HashSet<Vec<u8>>> = RefCell::default();
}

/// Runs the file that declares the class, the first time the class is wanted, as PHP's autoload does.
pub fn run_file(name: &[u8]) {
    declare_program();
    let Some(require) = REQUIRE.get() else {
        return;
    };
    let file = known().files.get(&folded(name)).cloned();
    let Some(file) = file.filter(|file| RAN.with_borrow_mut(|ran| ran.insert(file.clone()))) else {
        return;
    };
    let mut scope = Words::new(Mixed::Null);
    let text = || Text::new(Vec::new());
    let held = &raw mut scope;
    // SAFETY: the file runs in a scope of its own, and each value has one holder.
    let returned = unsafe { require(Text::new(file), true, held, Words::new(Mixed::Null), text(), text()) };
    // SAFETY: the file gave one holder of what it returns.
    drop(unsafe { returned.take() });
    // SAFETY: the scope holds one holder of what the file left in it.
    drop(unsafe { scope.take() });
}

/// Runs the file of a class compiled code is about to use, where that file does more than declare.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_load_class(name: Text) -> Words {
    let name = std::mem::ManuallyDrop::new(name);
    handlers::load_class(&name);

    Words::new(Mixed::Null)
}

/// Whether the program compiled the declaration whose text has this hash.
#[must_use]
pub fn declares_variant(hash: u64) -> bool {
    known().variants.contains_key(&hash)
}

/// Makes a name stand for the compiled declaration whose statement ran: of those with this text, the one below the
/// parent that is bound.
///
/// # Panics
///
/// Panics where the program has no compiled `Error`.
pub fn bind_variant(hash: u64) {
    let refused = {
        let mut names = changing();
        let bound = |parent: &[u8]| match parent.iter().position(|byte| *byte == 1) {
            Some(at) => names.aliases.get(&parent[..at]).is_some_and(|bound| bound == parent),
            None => true,
        };
        let found = names.variants.get(&hash).and_then(|held| held.iter().find(|variant| bound(&variant.parent)));
        match found.cloned() {
            None => Some("A class extends one that is not declared".to_owned()),
            // The class is declared already: it is the compiled one, or a file ran again.
            Some(Variant { name, key, .. }) if name == key || names.aliases.get(&name) == Some(&key) => None,
            Some(Variant { name, key, .. })
                if names.aliases.contains_key(&name) || names.classes.contains_key(&name) =>
            {
                let shown = names.classes.get(&key).map_or(&[][..], |held| &held.name);
                let shown = String::from_utf8_lossy(shown);

                Some(format!("Cannot declare class {shown}, because the name is already in use"))
            }
            Some(Variant { name, key, .. }) => {
                names.aliases.insert(name, key);

                None
            }
        }
    };
    if let Some(message) = refused {
        assert!(raise(b"Error", &message), "{message}");
    }
}

/// Declares a class the interpreter runs, and gives what its objects say their class by.
///
/// # Panics
///
/// Panics past four billion declarations.
#[must_use]
pub fn declare_interpreted(name: &[u8], parent: &[u8], above: &[Vec<u8>]) -> u32 {
    let mut names = changing();
    let key = folded(name);
    let declared = u32::try_from(names.interpreted.len()).unwrap_or_else(|_| panic!("too many classes are declared"));
    names.interpreted.push(key.clone());
    let above = names.listed(above);
    let parent = names.named(parent);
    let held = names.classes.entry(key).or_default();
    held.above = above;
    held.name = name.to_vec();
    held.parent = parent;
    held.interpreted = true;

    declared
}

pub fn declare_interfaces(name: &[u8], above: &[Vec<u8>]) {
    let mut names = changing();
    let above = names.listed(above);
    names.classes.entry(folded(name)).or_default().above = above;
}

/// Declares what makes objects of a declared class.
pub fn declare_maker(class: &[u8], make: Call, context: *const c_void) {
    let mut names = changing();
    names.classes.entry(folded(class)).or_default().make = Some(Callable { call: make, context });
}

/// Declares a method of a class, static or not, which `declared_by` declares.
pub fn declare_method(
    class: &[u8],
    method: &[u8],
    call: Call,
    context: *const c_void,
    visibility: Visibility,
    declared_by: &[u8],
    instance: bool,
) {
    let mut names = changing();
    let held = names.classes.entry(folded(class)).or_default();
    // A class of static methods alone is declared by its methods.
    if held.name.is_empty() {
        held.name = class.to_vec();
    }
    let callable = Callable { call, context };
    let method_held =
        Method { name: method.to_vec(), callable, instance, visibility, declared_by: declared_by.to_vec() };
    held.hooked |= method.starts_with(b"$");
    held.methods.insert(folded(method), method_held);
}

/// Declares the properties of a class the interpreter runs, in the order its objects hold them.
pub fn declare_slots(class: &[u8], slots: Vec<Slot>) {
    let mut names = changing();
    names.classes.entry(folded(class)).or_default().slots = slots;
}

/// Declares the properties of a declared class, in PHP's order.
pub fn declare_fields(class: &[u8], fields: &[Field]) {
    let declarations = fields.iter().map(|field| Declaration {
        name: field.name.to_vec(),
        declared_by: field.declared_by.to_vec(),
        visibility: field.visibility,
        read: field.read,
        written: field.written.to_vec(),
        write: field.write,
        takes: field.takes.to_vec(),
        state: field.state,
        writers: field.writers,
        strict: field.strict,
    });
    let mut names = changing();
    names.classes.entry(folded(class)).or_default().fields = declarations.collect();
}

/// Declares the methods and static properties of a class, an interface or a trait, in PHP's order.
pub fn declare_members(class: &[u8], methods: Vec<Member>, statics: Vec<Member>) {
    let mut names = changing();
    names.members.insert(folded(class), Listed { methods, statics });
}

/// What `get_class_methods` of the class answers to code of the class `from`, or of none: nothing where the class is
/// declared without its members, and an inner nothing where no class has the name.
pub(crate) fn class_methods(class: &[u8], from: &[u8]) -> Option<Option<Vec<Vec<u8>>>> {
    let mut names = known();
    let key = names.named(class);
    if !names.classes.contains_key(&key) {
        return Some(None);
    }
    let described;
    let methods = match names.members.get(&key) {
        Some(listed) => &listed.methods,
        None => {
            drop(names);
            described = crate::classes::methods_described(class)?;
            names = known();
            &described
        }
    };
    let reached = methods.iter().filter(|method| reached_by(&names, method, from));

    Some(Some(reached.map(|method| method.name.clone()).collect()))
}

fn reached_by(names: &Names, method: &Member, from: &[u8]) -> bool {
    let (declaring, from) = (folded(&method.declared_by), folded(from));
    match method.visibility {
        Visibility::Public => true,
        Visibility::Private => declaring == from,
        Visibility::Protected => {
            !from.is_empty() && (names.descends(&from, &declaring) || names.descends(&declaring, &from))
        }
    }
}

/// Whether the class declares a property of the name, static or not, as `property_exists` asks: nothing where only its
/// members, which were not declared, could say.
pub(crate) fn declares_property(class: &[u8], name: &[u8]) -> Option<bool> {
    if properties_declared(class).iter().any(|property| property.name == name) {
        return Some(true);
    }
    let names = known();
    let key = names.named(class);
    let Some(held) = names.classes.get(&key) else {
        return Some(false);
    };
    // A closure has no property, and lists no members.
    if held.above.iter().any(|above| above == b"closure" || above == b"Closure") {
        return Some(false);
    }
    let statics = &names.members.get(&key)?.statics;

    Some(statics.iter().any(|property| {
        property.name == name && (property.visibility != Visibility::Private || folded(&property.declared_by) == key)
    }))
}

/// Declares a constant or an enum case of a class, which `declared_by` declares.
pub fn declare_constant(
    class: &[u8],
    name: &[u8],
    visibility: Visibility,
    declared_by: &[u8],
    case: bool,
    call: Call,
    context: *const c_void,
) {
    let mut names = changing();
    let held = names.classes.entry(folded(class)).or_default();
    if held.name.is_empty() {
        held.name = class.to_vec();
    }
    let callable = Callable { call, context };
    let constant = Constant { visibility, declared_by: declared_by.to_vec(), case, callable };
    held.constants.insert(name.to_vec(), constant);
}

/// Declares an interface, and the ones it extends.
pub fn declare_interface(name: &[u8], extends: &[Vec<u8>]) {
    declare_as(name, Declares::Interface);
    declare_interfaces(name, extends);
}

/// Declares a trait.
pub fn declare_trait(name: &[u8]) {
    declare_as(name, Declares::Trait);
}

fn declare_as(name: &[u8], declares: Declares) {
    let mut names = changing();
    let held = names.classes.entry(folded(name)).or_default();
    held.name = name.to_vec();
    held.declares = declares;
}

/// Whether a class or an enum of the name is declared, as `class_exists` asks.
#[must_use]
pub fn is_class(name: &[u8]) -> bool {
    declares(name, Declares::Class)
}

/// Whether an enum of the name is declared.
#[must_use]
pub fn is_enum(name: &[u8]) -> bool {
    let names = known();
    let held = names.classes.get(&names.named(name));

    held.is_some_and(|held| held.declares == Declares::Class && held.above.iter().any(|above| above == b"unitenum"))
}

/// Whether a class, an interface, a trait or an enum of the name is declared.
#[must_use]
pub fn is_declared(name: &[u8]) -> bool {
    let names = known();

    names.classes.contains_key(&names.named(name))
}

/// Whether an interface of the name is declared.
#[must_use]
pub fn is_interface(name: &[u8]) -> bool {
    declares(name, Declares::Interface)
}

/// Whether a trait of the name is declared.
#[must_use]
pub fn is_trait(name: &[u8]) -> bool {
    declares(name, Declares::Trait)
}

fn declares(name: &[u8], wanted: Declares) -> bool {
    let names = known();

    names.classes.get(&names.named(name)).is_some_and(|held| held.declares == wanted)
}

/// The class's constant of the name: its own, or one it has from a parent or an interface, which a private one is not.
#[must_use]
pub fn class_constant(class: &[u8], name: &[u8]) -> Option<ClassConstant> {
    let names = known();
    let (visibility, declared_by, case, callable) = {
        let held = names.constant(&names.named(class), name, true)?;

        (held.visibility, held.declared_by.clone(), held.case, held.callable)
    };
    // The value may be what reads another name.
    drop(names);
    // SAFETY: what gives a constant's value gives one holder of it.
    let value = unsafe { run(callable, &[]).take() };

    Some(ClassConstant { visibility, declared_by, case, value })
}

/// The address of the table the object holds after its count.
fn table(object: *const c_void) -> usize {
    let header = object.cast::<*const c_void>();
    // SAFETY: the table follows the count.
    let table = unsafe { header.add(1) };
    // SAFETY: the object lives while the caller holds it.
    unsafe { table.read() }.addr()
}

/// What every object of a class the interpreter runs is stored by, so `serialize` reads it once for the class.
pub struct Form {
    pub class: Vec<u8>,
    /// Each property in the order of the object's fields: its name, who reaches it and the class that declares it.
    pub properties: Vec<(Vec<u8>, Visibility, Vec<u8>)>,
    /// Whether it has `__serialize`.
    pub serializes: bool,
    /// Whether it has `__sleep`.
    pub sleeps: bool,
}

/// The form of the class the table of names knows by `declared`.
#[must_use]
pub fn form(declared: u32) -> Option<Form> {
    let names = known();
    let class = names.classes.get(names.interpreted.get(declared as usize)?)?;
    let properties = class.slots.iter();

    Some(Form {
        class: class.name.clone(),
        properties: properties.map(|slot| (slot.name.clone(), slot.visibility, slot.declared_by.clone())).collect(),
        serializes: class.methods.contains_key(b"__serialize".as_slice()),
        sleeps: class.methods.contains_key(b"__sleep".as_slice()),
    })
}

/// The class and the properties of an object of a declared class, none for any other.
#[must_use]
pub fn shape(object: &Reference) -> Option<Shape> {
    let mut shape = slots(object)?;
    shape.properties.retain(|property| property.unwritten.is_none());

    Some(shape)
}

/// As `shape`, with each property that holds nothing yet, which keeps its place.
pub(crate) fn slots(object: &Reference) -> Option<Shape> {
    if let Some(properties) = std_class::properties(object) {
        return Some(dynamic_shape(&properties));
    }

    named_classes().and_then(|asked| (asked.slots)(object))
}

fn declared_slots(object: &Reference) -> Option<Shape> {
    if let Some((class, properties)) = date_time::properties(object) {
        let properties = properties.into_iter().map(|(name, value)| Property {
            name: name.to_vec(),
            visibility: Visibility::Public,
            declared_by: Vec::new(),
            value,
            unwritten: None,
        });

        return Some(Shape { class: class.to_vec(), properties: properties.collect() });
    }
    let names = known();
    if let Some((_, class)) = names.interpreted_class(object) {
        let properties = class.slots.iter().enumerate().filter_map(|(at, slot)| {
            Some(Property {
                name: slot.name.clone(),
                visibility: slot.visibility,
                declared_by: slot.declared_by.clone(),
                value: object.field(at)?,
                unwritten: (!object.field_is_written(at)?).then(|| slot.written.clone()),
            })
        });

        return Some(Shape { class: class.name.clone(), properties: properties.collect() });
    }
    let object = object.object();
    let class = names.classes.get(names.tables.get(&table(object))?)?;
    let properties = class.fields.iter().map(|field| {
        // SAFETY: the field was declared for objects of this class.
        let words = unsafe { (field.read)(object) };
        let unwritten = (!words.is_written()).then(|| field.written.clone());
        // SAFETY: reading a property gives one holder of its value.
        let value = unsafe { words.take() };

        Property {
            name: field.name.clone(),
            visibility: field.visibility,
            declared_by: field.declared_by.clone(),
            value,
            unwritten,
        }
    });

    Some(Shape { class: class.name.clone(), properties: properties.collect() })
}

/// How a property was declared, as reflection describes it.
pub(crate) struct ReflectedProperty {
    pub(crate) name: Vec<u8>,
    pub(crate) declared_by: Vec<u8>,
    pub(crate) visibility: Visibility,
}

/// The properties reflection lists for the class: its own first, then each parent's, none of them a parent's private
/// one.
pub(crate) fn properties_declared(class: &[u8]) -> Vec<ReflectedProperty> {
    let names = known();
    let key = names.named(class);
    let Some(held) = names.classes.get(&key) else {
        return Vec::new();
    };
    let fields = held.fields.iter().map(|field| (&field.name, &field.declared_by, field.visibility));
    let slots = held.slots.iter().map(|slot| (&slot.name, &slot.declared_by, slot.visibility));
    let all: Vec<_> = fields.chain(slots).collect();
    let mut listed = Vec::new();
    let mut at = key.clone();
    loop {
        for &(name, declared_by, visibility) in &all {
            if folded(declared_by) == at && (at == key || visibility != Visibility::Private) {
                let (name, declared_by) = (name.clone(), declared_by.clone());
                listed.push(ReflectedProperty { name, declared_by, visibility });
            }
        }
        match names.classes.get(&at) {
            Some(held) if !held.parent.is_empty() => at.clone_from(&held.parent),
            _ => return listed,
        }
    }
}

/// How the property of the name was declared by the class, or how the object holds it where no class declares it.
pub(crate) fn property_declared(class: &[u8], object: Option<&Reference>, name: &[u8]) -> Option<ReflectedProperty> {
    let declared = properties_declared(class).into_iter().find(|property| property.name == name);
    if declared.is_some() {
        return declared;
    }
    property_value(object?, name)?;

    Some(ReflectedProperty { name: name.to_vec(), declared_by: class.to_vec(), visibility: Visibility::Public })
}

/// The value the object holds as the property of the name, whether its class declares it or it was added.
pub(crate) fn property_value(object: &Reference, name: &[u8]) -> Option<Mixed> {
    match std_class::properties(object) {
        Some(properties) => properties.get(&crate::mixed::key_of(&Text::new(name.to_vec()))),
        None => field(object, name),
    }
}

/// The value of the property of the name, where the object's class declares it.
pub(crate) fn field(object: &Reference, name: &[u8]) -> Option<Mixed> {
    if let Some(value) = date_time::interval_property(object, name) {
        return Some(value);
    }
    let names = known();
    if let Some((_, class)) = names.interpreted_class(object) {
        let at = class.slots.iter().rposition(|slot| slot.name == name)?;
        if class.hooked {
            let (hook, held) = (class.hook(name, "get"), class.name.clone());
            let written_only = class.hook(name, "virtual").is_some() && class.hook(name, "set").is_some();
            drop(names);
            if let Some(hook) = hook {
                return Some(invoke_static(&held, &hook, vec![Mixed::Object(object.clone())], &held));
            }
            if written_only {
                refuse_hooked(&held, name, "write-only");
                return Some(Mixed::Null);
            }
        }
        return object.field(at);
    }
    let reference = object;
    let object = object.object();
    let class = names.classes.get(names.tables.get(&table(object))?)?;
    // A parent's private property of the name stands before the class's own.
    let Some(field) = class.fields.iter().rev().find(|field| field.name == name) else {
        if let Some(value) = crate::classes::reflection::property(reference, name) {
            return Some(value);
        }
        let (hook, held) = (class.hook(name, "get")?, class.name.clone());
        let object = Mixed::Object(reference.clone());
        drop(names);

        return Some(invoke_static(&held, &hook, vec![object], &held));
    };
    if class.hooked {
        let (hook, held) = (class.hook(name, "get"), class.name.clone());
        let written_only = class.hook(name, "virtual").is_some();
        let read = field.read;
        drop(names);
        if let Some(hook) = hook {
            return Some(invoke_static(&held, &hook, vec![Mixed::Object(reference.clone())], &held));
        }
        if written_only {
            refuse_hooked(&held, name, "write-only");
            return Some(Mixed::Null);
        }

        return Some(self::read(read, object));
    }

    Some(read(field.read, object))
}

/// The value the object holds for the property, which no hook of it changes.
pub(crate) fn raw_value(object: &Reference, name: &[u8]) -> Option<Mixed> {
    let names = known();
    if let Some((_, class)) = names.interpreted_class(object) {
        return object.field(class.slots.iter().rposition(|slot| slot.name == name)?);
    }
    let found = names.tables.get(&table(object.object())).and_then(|class| names.classes.get(class));
    let read = found.and_then(|class| class.fields.iter().rev().find(|field| field.name == name)).map(|held| held.read);
    drop(names);

    match read {
        Some(read) => Some(self::read(read, object.object())),
        None => property_value(object, name),
    }
}

/// PHP's constant of a class of its own that no program's names hold, as `Attribute`.
pub(crate) fn built_in_constant(class: &[u8], name: &[u8]) -> Option<i64> {
    let mut held =
        CLASS_CONSTANTS.iter().filter(|(classes, _)| classes.iter().any(|held| held.eq_ignore_ascii_case(class)));

    held.find_map(|(_, constants)| constants.iter().find(|(held, _)| *held == name).map(|(_, value)| *value))
}

/// The names of the constants the table holds for the class, its own and those it has from above it.
pub(crate) fn constants_of(class: &[u8]) -> Vec<Vec<u8>> {
    let names = known();
    let mut found: Vec<Vec<u8>> = Vec::new();
    let mut at = names.named(class);
    while let Some(held) = names.classes.get(&at) {
        let mut own: Vec<_> = held.constants.keys().filter(|name| !found.contains(name)).cloned().collect();
        own.sort_unstable();
        found.extend(own);
        at.clone_from(&held.parent);
    }

    found
}

/// Writes the property of a compiled class through its `set` hook, or throws where only its `get` hook reaches it. Gives
/// the value back where it has neither.
fn write_hooked(object: &Reference, name: &[u8], value: Mixed) -> Option<Mixed> {
    let names = known();
    let class = names.tables.get(&table(object.object())).and_then(|class| names.classes.get(class));
    let Some(class) = class.filter(|class| class.hooked) else {
        return Some(value);
    };
    let (hook, held) = (class.hook(name, "set"), class.name.clone());
    let read_only = class.hook(name, "virtual").is_some();
    drop(names);
    if let Some(hook) = hook {
        drop(invoke_static(&held, &hook, vec![Mixed::Object(object.clone()), value], &held));
        return None;
    }
    if read_only {
        refuse_hooked(&held, name, "read-only");
        return None;
    }

    Some(value)
}

/// Whether the object's class declares a property of the name, which no hook is run to answer.
pub(crate) fn has_slot(object: &Reference, name: &[u8]) -> bool {
    let names = known();
    if let Some((_, class)) = names.interpreted_class(object) {
        return class.slots.iter().any(|slot| slot.name == name);
    }
    let class = names.tables.get(&table(object.object())).and_then(|held| names.classes.get(held));

    class.is_some_and(|class| class.fields.iter().any(|field| field.name == name))
}

/// The class that declares the property of the name, where the object's class is a compiled one and nothing has written
/// the property.
pub(crate) fn never_written(object: &Reference, name: &[u8]) -> Option<Vec<u8>> {
    let names = known();
    let object = object.object();
    let class = names.classes.get(names.tables.get(&table(object))?)?;
    let field = class.fields.iter().rev().find(|field| field.name == name)?;
    // SAFETY: the field was declared for objects of this class.
    let words = unsafe { (field.read)(object) };
    if !words.is_written() {
        // A property with no type holds nothing only after an `unset`, which `removed` tells.
        return (!field.written.is_empty()).then(|| field.declared_by.clone());
    }
    // SAFETY: reading a property gives one holder of its value.
    drop(unsafe { words.take() });

    None
}

/// Whether the object holds a value for the property of the name, which a property that holds nothing until its first
/// write, a `late` one among them, does not.
pub(crate) fn initialized(object: &Reference, name: &[u8]) -> bool {
    let names = known();
    let class = names.tables.get(&table(object.object())).and_then(|class| names.classes.get(class));
    let Some(field) = class.and_then(|class| class.fields.iter().rev().find(|field| field.name == name)) else {
        drop(names);

        return never_written(object, name).is_none();
    };
    // SAFETY: the field was declared for objects of this class.
    let words = unsafe { (field.read)(object.object()) };
    let written = words.is_written();
    if written {
        // SAFETY: reading a property gives one holder of its value.
        drop(unsafe { words.take() });
    }

    written
}

/// Whether the object's class is a compiled one, and an `unset` removed the property of the name, which has no type.
pub(crate) fn removed(object: &Reference, name: &[u8]) -> bool {
    let names = known();
    let object = object.object();
    let Some(class) = names.tables.get(&table(object)).and_then(|class| names.classes.get(class)) else {
        return false;
    };
    let Some(field) = class.fields.iter().rev().find(|field| field.name == name) else {
        return false;
    };
    // SAFETY: the field was declared for objects of this class.
    let words = unsafe { (field.read)(object) };
    if words.is_written() {
        // SAFETY: reading a property gives one holder of its value.
        drop(unsafe { words.take() });

        return false;
    }

    field.written.is_empty()
}

impl Class {
    /// The name of the method that runs the property's hook, where there is one.
    fn hook(&self, property: &[u8], hook: &str) -> Option<Vec<u8>> {
        let method = [b"$".as_slice(), property, b"::", hook.as_bytes()].concat();

        self.methods.contains_key(&folded(&method)).then_some(method)
    }
}

/// Throws PHP's `Error` for a property that only its other hook reaches.
fn refuse_hooked(class: &[u8], name: &[u8], only: &str) {
    let class = String::from_utf8_lossy(class);
    let message = format!("Property {class}::${} is {only}", String::from_utf8_lossy(name));
    assert!(raise(b"error", &message), "{message}");
}

/// A property of a compiled class as a write by name finds it.
struct Place {
    name: Vec<u8>,
    declared_by: Vec<u8>,
    visibility: Visibility,
    read: Read,
    write: Call,
    takes: Vec<u8>,
    written: Vec<u8>,
    strict: bool,
    state: State,
    writers: Writers,
}

/// The properties of the object's class, where it is a compiled one.
fn places(object: &Reference) -> Option<(Vec<u8>, Vec<Place>)> {
    let names = known();
    if names.interpreted_class(object).is_some() {
        return None;
    }
    let class = names.classes.get(names.tables.get(&table(object.object()))?)?;
    let places = class.fields.iter().map(|field| Place {
        name: field.name.clone(),
        declared_by: field.declared_by.clone(),
        visibility: field.visibility,
        read: field.read,
        write: field.write,
        takes: field.takes.clone(),
        written: field.written.clone(),
        strict: field.strict,
        state: field.state,
        writers: field.writers,
    });

    Some((class.name.clone(), places.collect()))
}

/// Writes the value to the property, and gives false where it throws PHP's `TypeError`.
fn put(object: &Reference, class: &[u8], place: &Place, value: Mixed, reference: bool) -> bool {
    let mut value = value;
    let mask = place.strict.then(|| crate::compiled::mask_of(&place.written)).flatten();
    if let Some(mask) = mask {
        match crate::compiled::read_as(value, mask | crate::compiled::STRICT) {
            Ok(read) => value = read,
            Err(refused) => {
                let held = if reference { "reference held by property" } else { "property" };
                let message = format!(
                    "Cannot assign {} to {held} {}::${} of type {}",
                    type_name(&refused),
                    String::from_utf8_lossy(class).replace('.', "\\"),
                    String::from_utf8_lossy(&place.name),
                    String::from_utf8_lossy(&place.written)
                );
                assert!(raise(b"typeerror", &message), "{message}");

                return false;
            }
        }
    }
    let nullable = place.written.first() == Some(&b'?') && matches!(value, Mixed::Null);
    if !place.takes.is_empty() && !nullable && !is_a(&value, &place.takes) {
        let held = if reference { "reference held by property" } else { "property" };
        let wrote = if place.strict && !place.written.is_empty() { &place.written } else { &place.takes };
        let given = match &value {
            Mixed::Object(_) => String::from_utf8_lossy(&class_of(&value, b"")).replace('.', "\\"),
            _ => type_name(&value),
        };
        let message = format!(
            "Cannot assign {given} to {held} {}::${} of type {}",
            String::from_utf8_lossy(class).replace('.', "\\"),
            String::from_utf8_lossy(&place.name),
            String::from_utf8_lossy(wrote)
        );
        assert!(raise(b"typeerror", &message), "{message}");

        return false;
    }
    // A property bound to a reference stores through its cell, so the variable it is bound to sees the value.
    if let Some(cell) = Shared::of_value(&stored(place.read, object.object())) {
        cell.set(value);

        return true;
    }
    let passed = [Words::new(Mixed::Object(object.clone())), Words::new(value)];
    // SAFETY: a field's write was declared for objects of this class, and takes a holder of each of the two.
    let given = unsafe { (place.write)(std::ptr::null(), passed.as_ptr(), passed.len()) };
    // SAFETY: a call gives one holder of its result.
    drop(unsafe { given.take() });

    true
}

/// Refuses PHP's `unset` of `$object->name` from code of the class `from` where the object's class declares the
/// property, with PHP's `Error`, and gives whether it did.
pub(crate) fn refused_unset(object: &Reference, name: &[u8], from: &[u8]) -> bool {
    let Some((class, places)) = places(object) else {
        return false;
    };
    let Some(place) = places.iter().rev().find(|place| place.name == name) else {
        return false;
    };
    let shown = |name: &[u8]| String::from_utf8_lossy(name).into_owned();
    let (class, name) = (shown(&class), shown(name));
    let narrowed = match place.writers {
        Writers::Readers => None,
        Writers::Protected => (!reaches(Visibility::Protected, &place.declared_by, from)).then_some("protected(set)"),
        Writers::Private => (!reaches(Visibility::Private, &place.declared_by, from)).then_some("private(set)"),
        Writers::Once => Some("readonly"),
    };
    let message = if !reaches(place.visibility, &place.declared_by, from) {
        let kind = if place.visibility == Visibility::Private { "private" } else { "protected" };
        format!("Cannot access {kind} property {class}::${name}")
    } else if let Some(narrowed) = narrowed {
        let scope = match place.writers {
            Writers::Once => String::new(),
            _ if from.is_empty() => " from global scope".to_owned(),
            _ => format!(" from scope {}", shown(from)),
        };
        format!("Cannot unset {narrowed} property {class}::${name}{scope}")
    } else {
        format!("An `unset` of the declared property {class}::${name} is not answered yet")
    };
    assert!(raise(b"error", &message), "{message}");

    true
}

/// PHP's `$object->name = $value` from code of the class `from`, or of none, where the object's class is a compiled
/// one. Gives the value back where it is not.
pub(crate) fn write_field(object: &Reference, name: &[u8], value: Mixed, from: &[u8]) -> Option<Mixed> {
    write_field_by(object, name, value, from, Write::Plain)
}

/// What makes a write of a property by its name.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Write {
    Plain,
    /// A reference the property holds, whose `TypeError` says so.
    Reference,
    /// `clone()` with properties, which gives a `readonly` one of the copy a new value.
    Copy,
}

/// [`write_field`], made by something else than a plain write.
pub(crate) fn write_field_by(object: &Reference, name: &[u8], value: Mixed, from: &[u8], by: Write) -> Option<Mixed> {
    let value = date_time::set_interval_property(object, name, value)?;
    let Some((class, places)) = places(object) else {
        return Some(value);
    };
    let shown = |name: &[u8]| String::from_utf8_lossy(name).into_owned();
    let Some(place) = places.iter().rev().find(|place| place.name == name) else {
        let written = Text::new(name.to_vec());
        if overloaded::call(object, b"__set", &written, Some(value)).is_some() {
            return None;
        }
        let message = format!(
            "A write of the property {}::${}, which no class declares, is not answered yet",
            shown(&class),
            shown(name)
        );
        assert!(raise(b"error", &message), "{message}");

        return None;
    };
    // PHP's words for why code of the class `from` may not write a property that it reads.
    let narrowed = match place.writers {
        Writers::Readers => None,
        Writers::Protected => (!reaches(Visibility::Protected, &place.declared_by, from)).then_some("protected(set)"),
        Writers::Private => (!reaches(Visibility::Private, &place.declared_by, from)).then_some("private(set)"),
        Writers::Once if by == Write::Copy => {
            (!reaches(Visibility::Protected, &place.declared_by, from)).then_some("protected(set) readonly")
        }
        Writers::Once => Some("readonly"),
    };
    if let Some(narrowed) = narrowed {
        // A `readonly` property's message names no scope, but where a copy's may be written from one.
        let scope = match place.writers {
            Writers::Once if by != Write::Copy => String::new(),
            _ if from.is_empty() => " from global scope".to_owned(),
            _ => format!(" from scope {}", shown(from)),
        };
        let holder = shown(&place.declared_by);
        let message = format!("Cannot modify {narrowed} property {holder}::${}{scope}", shown(name));
        assert!(raise(b"error", &message), "{message}");

        return None;
    }
    if is_a(&Mixed::Object(object.clone()), b"UnitEnum") {
        let message = format!("Cannot modify readonly property {}::${}", shown(&class), shown(name));
        assert!(raise(b"error", &message), "{message}");

        return None;
    }
    if !reaches(place.visibility, &place.declared_by, from) {
        let kind = if place.visibility == Visibility::Private { "private" } else { "protected" };
        let message = format!("Cannot access {kind} property {}::${}", shown(&class), shown(name));
        assert!(raise(b"error", &message), "{message}");

        return None;
    }
    if let Some(value) = write_hooked(object, name, value) {
        put(object, &class, place, value, by == Write::Reference);
    }

    None
}

/// An object of the class with no constructor run, where the program compiled it.
fn bare(class: &[u8]) -> Option<Mixed> {
    has_method(class, BARE).then(|| invoke_static(class, BARE, Vec::new(), class))
}

/// The first property compiled code reads with no check, which nothing has written on an object no constructor ran on.
pub(crate) fn unchecked_property(class: &[u8]) -> Option<Vec<u8>> {
    let names = known();
    let held = names.classes.get(&names.named(class))?;

    held.fields.iter().find(|field| field.state == State::Unchecked).map(|field| field.name.clone())
}

/// The object PHP's `unserialize` makes of the class before it reads the data, with no constructor run. None where
/// the program compiled no such class.
pub(crate) fn bare_of(class: &[u8]) -> Option<Mixed> {
    handlers::load_class(class);

    bare(class)
}

/// Fills the object with the properties `data`, or hands the data to its `__unserialize`. What the class refuses it
/// throws.
pub(crate) fn restore(value: &Mixed, data: &Array) {
    let Mixed::Object(object) = &value else {
        return;
    };
    let Some((name, places)) = places(object) else {
        return;
    };
    if has_method(&name, b"__unserialize") {
        drop(invoke_method(b"__unserialize", vec![value.clone(), Mixed::Array(data.clone())], &name));

        return;
    }
    let shown = |name: &[u8]| String::from_utf8_lossy(name).into_owned();
    let keys: Vec<[Vec<u8>; 2]> = places
        .iter()
        .map(|place| {
            let mangled = match place.visibility {
                Visibility::Public => place.name.clone(),
                Visibility::Protected => [b"\0*\0".as_slice(), &place.name].concat(),
                Visibility::Private => [b"\0", place.declared_by.as_slice(), b"\0", &place.name].concat(),
            };

            [mangled, place.name.clone()]
        })
        .collect();
    let mut filled = vec![false; places.len()];
    for (key, held) in data.iter() {
        let key = match key {
            Key::Text(text) => text.to_vec(),
            Key::Word(word) => word.to_string().into_bytes(),
            Key::Object(_) => no_object_key(),
        };
        // A key names a property as the data was written, or by its plain name.
        let at = (0..2).find_map(|form| keys.iter().rposition(|forms| forms[form] == key));
        let Some(at) = at else {
            let message = format!(
                "unserialize() of the property {}::${}, which no class declares, is not answered yet",
                shown(&name),
                shown(&key)
            );
            assert!(raise(b"error", &message), "{message}");

            return;
        };
        if !put(object, &name, &places[at], held, false) {
            return;
        }
        filled[at] = true;
    }
    if has_method(&name, b"__wakeup") {
        drop(invoke_method(b"__wakeup", vec![value.clone()], &name));

        return;
    }
    let missing = places.iter().zip(&filled).find(|(place, filled)| place.state != State::Held && !**filled);
    if let Some((place, _)) = missing {
        let message = format!(
            "Typed property {}::${} must not be accessed before initialization",
            shown(&place.declared_by),
            shown(&place.name)
        );
        assert!(raise(b"error", &message), "{message}");
    }
}

/// Writes the property of the name, where the object's class is one the interpreter runs and declares it, and throws
/// PHP's `TypeError` where its type does not take the value. Gives the value back where there is no such property.
pub(crate) fn set_field(object: &Reference, name: &[u8], value: Mixed) -> Option<Mixed> {
    let value = date_time::set_interval_property(object, name, value)?;
    let names = known();
    let found = names.interpreted_class(object).and_then(|(_, class)| {
        let at = class.slots.iter().rposition(|slot| slot.name == name)?;

        let hooks = class.hooked.then(|| {
            let read_only = class.hook(name, "virtual").is_some() && class.hook(name, "get").is_some();
            (class.hook(name, "set"), read_only)
        });

        Some((at, class.slots[at].kind, class.name.clone(), hooks))
    });
    drop(names);
    let Some((at, kind, class, hooks)) = found else {
        return Some(value);
    };
    match hooks {
        Some((Some(hook), _)) => {
            let passed = vec![Mixed::Object(object.clone()), value];
            drop(invoke_static(&class, &hook, passed, &class));
            return None;
        }
        Some((None, true)) => {
            refuse_hooked(&class, name, "read-only");
            return None;
        }
        _ => {}
    }
    match kind.holds(value) {
        // Dropping the old value may run code of the program, so no lock is held here.
        Ok(value) => {
            let _ = object.set_field(at, value);
        }
        Err(value) => {
            let message = format!(
                "Cannot assign {} to property {}::${} of type {}",
                type_name(&value),
                String::from_utf8_lossy(&class),
                String::from_utf8_lossy(name),
                kind.written()
            );
            assert!(raise(b"TypeError", &message), "{message}");
        }
    }

    None
}

fn dynamic_shape(properties: &Array) -> Shape {
    let properties = properties.iter().map(|(key, value)| Property {
        name: match key {
            Key::Text(name) => name.to_vec(),
            Key::Word(word) => word.to_string().into_bytes(),
            Key::Object(_) => no_object_key(),
        },
        visibility: Visibility::Public,
        declared_by: Vec::new(),
        value,
        unwritten: None,
    });

    Shape { class: std_class::NAME.to_vec(), properties: properties.collect() }
}

/// What the property holds, as its place holds it: the cell of a property bound to a reference stands for it.
fn stored(field: Read, object: *const c_void) -> Mixed {
    // SAFETY: the field was declared for objects of this class.
    let words = unsafe { field(object) };

    // SAFETY: reading a property gives one holder of its value.
    unsafe { words.take() }
}

/// The value of the property, which a property bound to a reference reads through its cell.
fn read(field: Read, object: *const c_void) -> Mixed {
    let value = stored(field, object);

    Shared::of_value(&value).map_or(value, |cell| cell.get())
}

fn run(callable: Callable, arguments: &[Words]) -> Words {
    // SAFETY: the function was declared with this context, and the arguments are the caller's to give.
    unsafe { (callable.call)(callable.context, arguments.as_ptr(), arguments.len()) }
}

/// What a call of a method by name runs.
enum Found {
    Method(Callable),
    /// The class's `__call` or `__callStatic`, which takes the name and the arguments.
    Magic(Callable),
    /// Why PHP calls nothing.
    Refused(String),
}

impl Names {
    fn declare_built_in(&mut self, class: &BuiltIn) {
        let key = folded(class.name);
        self.tables.insert(std::ptr::from_ref(class.table).addr(), key.clone());
        let held = self.classes.entry(key).or_default();
        held.name = class.name.to_vec();
        held.make = Some(Callable { call: class.make, context: std::ptr::null() });
        let methods = class.methods.iter().map(|method| (method, true));
        for (&(name, call), instance) in methods.chain(class.statics.iter().map(|method| (method, false))) {
            self.declare_built_in_method(class.name, name, call, instance);
        }
    }

    /// Puts one built-in class below another, whose methods it has beside its own.
    fn inherit(&mut self, class: &[u8], parent: &[u8]) {
        let methods: Vec<_> = self
            .classes
            .get(&folded(parent))
            .iter()
            .flat_map(|held| &held.methods)
            .map(|(name, held)| {
                let (callable, declared_by) = (held.callable, held.declared_by.clone());
                let method = Method { name: held.name.clone(), declared_by, callable, ..*held };

                (name.clone(), method)
            })
            .collect();
        let held = self.classes.entry(folded(class)).or_default();
        held.parent = folded(parent);
        for (name, method) in methods {
            held.methods.entry(name).or_insert(method);
        }
    }

    /// Declares each built-in class's constants, once the classes are declared.
    fn declare_built_in_constants(&mut self) {
        for (classes, constants) in CLASS_TEXT_CONSTANTS {
            for class in *classes {
                let held = self.classes.entry(folded(class)).or_default();
                for (name, value) in *constants {
                    let context = std::ptr::from_ref(value).cast();
                    let callable = Callable { call: constant_text, context };
                    let (visibility, declared_by) = (Visibility::Public, classes[0].to_vec());
                    let constant = Constant { visibility, declared_by, case: false, callable };
                    held.constants.insert(name.to_vec(), constant);
                }
            }
        }
        for &(classes, constants) in CLASS_CONSTANTS {
            for class in classes {
                let Some(held) = self.classes.get_mut(&folded(class)) else {
                    continue;
                };
                for &(name, value) in constants {
                    let context = std::ptr::without_provenance(usize::try_from(value).unwrap_or_default());
                    let callable = Callable { call: constant_value, context };
                    let (visibility, declared_by) = (Visibility::Public, classes[0].to_vec());
                    let constant = Constant { visibility, declared_by, case: false, callable };
                    held.constants.insert(name.to_vec(), constant);
                }
            }
        }
    }

    fn declare_built_in_method(&mut self, class: &[u8], name: &[u8], call: Call, instance: bool) {
        let callable = Callable { call, context: std::ptr::null() };
        let declared_by = class.to_vec();
        let method = Method { name: name.to_vec(), callable, instance, visibility: Visibility::Public, declared_by };
        self.classes.entry(folded(class)).or_default().methods.insert(folded(name), method);
    }

    /// The class of an object the interpreter runs, by the name it is declared under.
    fn interpreted_class(&self, object: &Reference) -> Option<(&[u8], &Class)> {
        let key = self.interpreted.get(object.declared()? as usize)?;

        Some((key, self.classes.get(key)?))
    }

    /// Adds what the class of the folded name is below, and what its parents are.
    fn gather(&self, class: &[u8], interfaces: &mut Vec<Vec<u8>>) {
        let Some(held) = self.classes.get(class) else {
            return;
        };
        if !held.parent.is_empty() {
            self.gather(&held.parent, interfaces);
        }
        for above in &held.above {
            if !interfaces.contains(above) {
                interfaces.push(above.clone());
            }
        }
    }

    fn declared_name(&self, key: &[u8]) -> Vec<u8> {
        let declared = self.classes.get(key).filter(|class| !class.name.is_empty()).map(|class| class.name.clone());

        declared.unwrap_or_else(|| key.to_vec())
    }

    /// Whether the class is the ancestor or extends it. Both names are folded.
    fn descends(&self, class: &[u8], ancestor: &[u8]) -> bool {
        // A compiled class names each class above it as PHP writes it, with `\` for each `.` of its declared name.
        let named = |above: &[u8]| {
            above.len() == ancestor.len()
                && above.iter().zip(ancestor).all(|(&found, &byte)| found == byte || found == b'\\' && byte == b'.')
        };
        let mut at = class;
        while at != ancestor {
            match self.classes.get(at) {
                Some(held) if held.above.iter().any(|above| named(above)) => return true,
                Some(held) if !held.parent.is_empty() => at = &held.parent,
                _ => return false,
            }
        }

        true
    }

    fn listed(&mut self, above: &[Vec<u8>]) -> Vec<Vec<u8>> {
        let mut found: Vec<Vec<u8>> = above.iter().map(|name| folded(name)).collect();
        for name in above {
            if let Some(held) = self.classes.get(&folded(name)) {
                found.extend(held.above.iter().cloned());
            }
        }
        self.above.extend(found.iter().cloned());

        found
    }

    fn class_of(&self, object: &Reference) -> Option<&Vec<u8>> {
        match object.declared() {
            Some(declared) => self.interpreted.get(declared as usize),
            None => self.tables.get(&table(object.object())),
        }
    }

    /// The constant of the name that the class of the folded name `key` declares, or takes from above it.
    fn constant(&self, key: &[u8], name: &[u8], own: bool) -> Option<&Constant> {
        let class = self.classes.get(key)?;
        if let Some(found) = class.constants.get(name)
            && (own || found.visibility != Visibility::Private)
        {
            return Some(found);
        }
        let above = std::iter::once(&class.parent).filter(|parent| !parent.is_empty()).chain(&class.above);

        above.into_iter().find_map(|above| self.constant(above, name, false))
    }

    /// The highest class above `class` that has the method for classes below it, which a protected call is checked
    /// against.
    fn first_declaring<'names>(&'names self, class: &'names [u8], method: &[u8]) -> &'names [u8] {
        let mut at = class;
        while let Some(parent) = self.classes.get(at).map(|held| held.parent.as_slice()) {
            let inherited = self.classes.get(parent).and_then(|held| held.methods.get(method));
            if inherited.is_none_or(|held| held.visibility == Visibility::Private) {
                break;
            }
            at = parent;
        }

        at
    }

    /// What a call of `method` on the class of the folded name `key` runs, from code of the class `from`, or of no
    /// class.
    fn method(&self, key: &[u8], method: &[u8], from: &[u8], magic: &[u8]) -> Found {
        let (wanted, from_key) = (Folded::new(method), Folded::new(from));
        let (wanted, from_key) = (&*wanted, &*from_key);
        // The calling class's own private method goes before what a class below it declares under the name.
        let own = Some(from_key)
            .filter(|from_key| !from_key.is_empty())
            .and_then(|from_key| self.classes.get(from_key))
            .and_then(|held| held.methods.get(wanted))
            .filter(|held| held.visibility == Visibility::Private && *Folded::new(&held.declared_by) == *from_key);
        if let Some(own) = own
            && self.descends(key, from_key)
        {
            return Found::Method(own.callable);
        }
        let class = self.classes.get(key);
        // A trait the program declares gives a method to the plain class that uses it, which declares none itself.
        let from_traits = || {
            uses_of(key)
                .iter()
                .find_map(|used| self.classes.get(&folded(used)).and_then(|held| held.methods.get(wanted)))
        };
        let found = class.and_then(|held| held.methods.get(wanted)).or_else(from_traits);
        if let Some(found) = found {
            let declaring = Folded::new(&found.declared_by);
            let reached = match found.visibility {
                Visibility::Public => true,
                Visibility::Private => *from_key == *declaring,
                Visibility::Protected => {
                    let first = self.first_declaring(&declaring, wanted);
                    !from_key.is_empty() && (self.descends(from_key, first) || self.descends(first, from_key))
                }
            };
            if reached {
                return Found::Method(found.callable);
            }
        }
        let name = class.map_or(key, |held| held.name.as_slice());
        // `__call` takes no call of the object itself.
        if found.is_none() && wanted == b"__invoke" {
            return Found::Refused(format!("Object of type {} is not callable", String::from_utf8_lossy(name)));
        }
        if let Some(magic) = class.and_then(|held| held.methods.get(magic)) {
            return Found::Magic(magic.callable);
        }
        let called = format!("{}::{}()", String::from_utf8_lossy(name), String::from_utf8_lossy(method));
        let Some(found) = found else {
            return Found::Refused(format!("Call to undefined method {called}"));
        };
        let visibility = if found.visibility == Visibility::Private { "private" } else { "protected" };
        let scope = if from.is_empty() {
            "global scope".to_owned()
        } else {
            format!("scope {}", String::from_utf8_lossy(from))
        };

        Found::Refused(format!("Call to {visibility} method {called} from {scope}"))
    }
}

/// The words `__call` takes after the object: the method's name, and the arguments as an array, which holds what the
/// caller gave.
fn magic_arguments(method: &[u8], arguments: &[Words]) -> [Words; 2] {
    let mut held = Array::new();
    for argument in arguments {
        // SAFETY: the caller gives one holder of each.
        held.push(unsafe { argument.take() });
    }

    [Words::new(Mixed::String(Text::new(method.to_vec()))), Words::new(Mixed::Array(held))]
}

fn missing(what: &str, name: &[u8]) -> String {
    format!("Call to undefined {what} {}()", String::from_utf8_lossy(name))
}

/// Reads the arguments of a call by name into `out`.
///
/// `out` has a place for each argument the method's function takes, past the first `first` of them, its object. `signature` holds the method's name, then a line for each parameter: its name, the
/// type it writes, its mask or nothing, and whether it has a default, between tabs. It gives how many places hold an
/// argument, or `usize::MAX` where PHP throws for the arguments, which it has then thrown.
///
/// # Panics
///
/// Panics where PHP throws and the program has no compiled class of what it throws.
///
/// # Safety
///
/// `arguments` holds `count` values with a holder of each, and `out` a place for `first` and each parameter.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_arguments(
    signature: Text,
    arguments: *const Words,
    count: usize,
    first: usize,
    out: *mut Words,
) -> usize {
    let signature = String::from_utf8_lossy(&signature).into_owned();
    let mut lines = signature.lines();
    let method = lines.next().unwrap_or_default();
    let parameters: Vec<Vec<&str>> = lines.map(|line| line.split('\t').collect()).collect();
    let total = first + parameters.len();
    // SAFETY: the caller's array holds `count` values, whose holders this takes.
    let arguments = unsafe { std::slice::from_raw_parts(arguments, count) };
    // SAFETY: as above.
    let mut given: Vec<Mixed> = arguments.iter().map(|held| unsafe { held.take() }).collect();
    let passed = count.saturating_sub(first);
    let gaps = GAPS.take();
    TAKEN_GAPS.set(gaps);
    let left = |place: usize| place < 64 && gaps & (1 << place) != 0;
    let required = parameters.iter().rposition(|held| held.get(3) == Some(&"0")).map_or(0, |last| last + 1);
    if passed < required {
        let many = if required == parameters.len() { "exactly" } else { "at least" };
        let why = format!("Too few arguments to function {method}(), {passed} passed and {many} {required} expected");
        assert!(raise(b"argumentcounterror", &why), "{why}");

        return usize::MAX;
    }
    let gathers = parameters.last().and_then(|held| held.first()).is_some_and(|name| name.starts_with("..."));
    let references = |place: usize| parameters.get(place).is_some_and(|held| held[0].starts_with(REFERENCE));
    // A parameter by reference takes the value a caller shares, or else a value of its own.
    for (place, value) in given.iter_mut().enumerate().skip(first) {
        if place - first < passed && references(place - first) && !left(place - first) {
            let held = std::mem::replace(value, Mixed::Null);
            *value = Shared::of_value(&held).unwrap_or_else(|| Shared::new(held)).into_value();
        }
    }
    // A variadic parameter takes each argument from its place on, and checks each.
    let taking = |place: usize| parameters.get(place).or_else(|| parameters.last().filter(|_| gathers));
    for (place, held) in (0..passed).filter(|&place| !left(place)).filter_map(|place| Some((place, taking(place)?))) {
        let [name, written, mask, _] = held.as_slice() else {
            continue;
        };
        // A variadic parameter of no type takes each value as it is.
        let untyped = written.is_empty() && name.starts_with("...");
        let (false, Ok(mask), Some(value)) = (untyped, mask.parse::<u64>(), given.get_mut(first + place)) else {
            continue;
        };
        let gathered = name.starts_with("...");
        let shared = if references(place) { Shared::of_value(value) } else { None };
        let read = match &shared {
            Some(shared) => shared.get(),
            None => std::mem::replace(value, Mixed::Null),
        };
        let read = crate::compiled::read_as(read, mask);
        match read.and_then(|read| if gathered { of_named_class(read, written) } else { Ok(read) }) {
            Ok(read) => match &shared {
                Some(shared) => shared.set(read),
                None => *value = read,
            },
            Err(refused) => {
                let was = type_name(&refused);
                let position = place + 1;
                // PHP names no argument that a variadic parameter gathers.
                let shown = if gathered { String::new() } else { format!(" ({})", name.trim_start_matches(REFERENCE)) };
                let why = format!("{method}(): Argument #{position}{shown} must be of type {written}, {was} given");
                assert!(raise(b"typeerror", &why), "{why}");

                return usize::MAX;
            }
        }
    }
    let from = total.saturating_sub(1);
    // A function that reads its arguments is told how many the call passed, and those no parameter takes.
    let beyond = if gathers || given.len() <= total { Array::new() } else { Array::list(given[total..].to_vec()) };
    crate::library::arguments::passed_by_name(i64::try_from(passed).unwrap_or(i64::MAX), beyond);
    let holds = if gathers && given.len() > from {
        let rest = given.split_off(from);
        given.push(Mixed::Array(Array::list(rest)));
        total
    } else {
        count.min(total)
    };
    given.truncate(holds);
    given.resize(total, Mixed::Null);
    for (at, value) in given.into_iter().enumerate() {
        // SAFETY: `out` has a place for each.
        let place = unsafe { out.add(at) };
        // SAFETY: as above.
        unsafe { place.write(Words::new(value)) };
    }

    holds.max(first)
}

/// The value, or the object of no class the written type names. A variadic parameter's function checks none itself.
fn of_named_class(value: Mixed, written: &str) -> Result<Mixed, Mixed> {
    let classes = written.strip_prefix('?').unwrap_or(written);
    let any = classes.split('|').any(|one| matches!(one, "object" | "callable" | "iterable" | "mixed"));

    if !any && is_of_another(&value, classes.as_bytes()) { Err(value) } else { Ok(value) }
}

/// A copy of the object with its properties, which `__clone` has not run on.
///
/// It gives nothing for what the interpreter does not copy: a value that is no object, and an object of a class that
/// compiled code made.
#[must_use]
pub fn copied(value: &Mixed) -> Option<Mixed> {
    let Mixed::Object(object) = value else {
        return None;
    };
    if let Some(copy) = date_time::cloned(object)
        .or_else(|| hash_context::cloned(value))
        .or_else(|| curl::cloned(value))
        .or_else(|| crate::classes::collected(object))
    {
        return Some(copy);
    }
    if let Some(properties) = object.properties() {
        let copy = Reference::dynamic();
        copy.edit_properties(|held| *held = properties);

        return Some(Mixed::Object(copy));
    }
    let names = known();
    let slots = &names.interpreted_class(object)?.1.slots;
    let fields = slots.len();
    // A class written in the place of a built-in one keeps the built-in object in a property of this name.
    let kept = slots.iter().position(|slot| slot.name == b"sharpHeld");
    drop(names);
    let copy = Reference::instance(object.class()?, object.declared()?, fields);
    for at in 0..fields {
        if object.field_is_written(at)? {
            let value = object.field(at)?;
            let value = if kept == Some(at) { copied(&value).unwrap_or(value) } else { value };
            copy.set_field(at, value)?;
        } else {
            copy.unwrite_field(at)?;
        }
    }

    Some(Mixed::Object(copy))
}

/// PHP's `clone` of a value compiled code knows no class of, from code of the class `from`: a copy of the object, on
/// which its `__clone` then runs.
///
/// # Panics
///
/// Panics where PHP throws and the program has no compiled `Error`.
///
/// # Safety
///
/// `value` points at one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_clone_object(value: *const Words, from: Text) -> Words {
    let from = std::mem::ManuallyDrop::new(from);
    // SAFETY: the caller's contract above.
    let value = (*unsafe { &*value }.lent()).clone();

    Words::new(cloned(&value, &from))
}

/// `clone($object, $properties)` by code of the class `from`: a copy, with the properties written as that code may.
///
/// # Panics
///
/// As [`sharp_clone_object`].
///
/// # Safety
///
/// `value` and `properties` each point at one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_clone_with(value: *const Words, properties: *const Words, from: Text) -> Words {
    let from = std::mem::ManuallyDrop::new(from);
    // SAFETY: the caller's contract above.
    let [value, properties] = [value, properties].map(|held| (*unsafe { &*held }.lent()).clone());

    Words::new(cloned_with(&value, &properties, &from))
}

/// The copy `clone()` makes, each of the properties then written in order by code of the class `from`.
pub(crate) fn cloned_with(value: &Mixed, properties: &Mixed, from: &[u8]) -> Mixed {
    let Mixed::Array(properties) = properties else {
        let given = type_name(properties);
        let message = format!("clone(): Argument #2 ($withProperties) must be of type array, {given} given");
        assert!(raise(b"TypeError", &message), "{message}");

        return Mixed::Null;
    };
    let copy = cloned(value, from);
    let (Mixed::Object(object), false) = (&copy, crate::throw::throwing()) else {
        return Mixed::Null;
    };
    for (key, value) in properties.iter() {
        let name = match key {
            Key::Word(number) => Text::new(number.to_string().into_bytes()),
            Key::Text(name) => name,
            Key::Object(_) => continue,
        };
        if let Some(value) = write_field_by(object, &name, value, from, Write::Copy) {
            crate::classes::std_class::set_property(&copy, &name, value);
        }
        if crate::throw::throwing() {
            return Mixed::Null;
        }
    }

    copy
}

fn cloned(value: &Mixed, from: &[u8]) -> Mixed {
    let class = class_of(value, b"");
    let copy = if matches!(value, Mixed::Object(_)) && has_method(&class, COPIES) {
        Some(invoke_static(&class, COPIES, vec![value.clone()], &class))
    } else if matches!(value, Mixed::Object(_)) {
        copied(value)
    } else {
        let message = format!("clone(): Argument #1 ($object) must be of type object, {} given", type_name(value));
        assert!(raise(b"TypeError", &message), "{message}");

        return Mixed::Null;
    };
    let Some(copy) = copy else {
        let message = "Trying to clone an uncloneable object";
        assert!(raise(b"Error", message), "{message}");

        return Mixed::Null;
    };
    if has_method(&class, b"__clone") {
        let held = Words::new(copy.clone());
        // SAFETY: a declared method gives one holder of its result.
        drop(unsafe { call_method(b"__clone", &[held], from).take() });
    }

    copy
}

/// The name under which a compiled class registers how its objects are copied.
const COPIES: &[u8] = b"\x03copy";

/// The value's type as an operator's error names it, which says `bool` for either bool.
#[must_use]
pub fn operand_name(value: &Mixed) -> String {
    match value {
        Mixed::Bool(_) => "bool".to_owned(),
        _ => type_name(value),
    }
}

/// What PHP's messages call the type of the value.
/// A value's type as PHP's messages name it.
#[must_use]
pub fn type_name(value: &Mixed) -> String {
    match value {
        Mixed::Null => "null",
        Mixed::Bool(true) => "true",
        Mixed::Bool(false) => "false",
        Mixed::Int(_) => "int",
        Mixed::Float(_) => "float",
        Mixed::String(_) => "string",
        Mixed::Array(_) | Mixed::Map(_) | Mixed::Set(_) => "array",
        Mixed::Resource(_) => "resource",
        Mixed::Object(_) => return String::from_utf8_lossy(&class_of(value, b"object")).into_owned(),
    }
    .to_owned()
}

/// Where the running call is made: its file and line, the class whose code makes it, and the class `static` means
/// there. A class is empty where no class holds the code.
#[derive(Clone, Copy)]
struct Site {
    file: *const [u8],
    line: i64,
    class: *const [u8],
    called: *const [u8],
}

const NOWHERE: Site = Site { file: &[], line: 0, class: &[], called: &[] };

thread_local! {
    /// The site of the call that runs, whose names live while it does.
    static SITE: Cell<Site> = const { Cell::new(NOWHERE) };
}

/// Puts the outer call's site back, also when the call unwinds.
struct Outer(Site);

impl Drop for Outer {
    fn drop(&mut self) {
        SITE.set(self.0);
    }
}

/// Runs a call a text makes at the line of its file, where a warning the call raises is reported, from code of `class`
/// where `static` means `called`.
pub fn calling_at<R>(file: &[u8], line: i64, class: &[u8], called: &[u8], call: impl FnOnce() -> R) -> R {
    let _outer = Outer(SITE.replace(Site { file, line, class, called }));

    call()
}

/// Runs a call compiled code makes from code of `class` where `static` means `called`, at the line that runs.
pub fn calling_from<R>(class: &[u8], called: &[u8], call: impl FnOnce() -> R) -> R {
    let site = SITE.get();
    let _outer = Outer(SITE.replace(Site { class, called, ..site }));

    call()
}

/// Runs a switch to another stack, whose calls leave this stack's site as it was.
pub(crate) fn keeping_site<R>(switch: impl FnOnce() -> R) -> R {
    let _outer = Outer(SITE.get());

    switch()
}

/// Runs `used` with the class whose code makes the running call, and the class `static` means there.
pub(crate) fn caller<R>(used: impl FnOnce(&[u8], &[u8]) -> R) -> R {
    let site = SITE.get();
    // SAFETY: `calling_at` holds the names while its call runs, and puts the outer ones back when it ends.
    let class = unsafe { &*site.class };
    // SAFETY: as above.
    let called = unsafe { &*site.called };

    used(class, called)
}

/// The class that `self`, `static` or `parent` names in code of `class` where `static` means `called`, or the name
/// itself.
fn scope<'held>(name: &'held [u8], class: &'held [u8], called: &'held [u8]) -> Cow<'held, [u8]> {
    match folded(name).as_slice() {
        b"self" if !class.is_empty() => Cow::Borrowed(class),
        b"static" if !called.is_empty() => Cow::Borrowed(called),
        b"parent" if !class.is_empty() => Cow::Owned(parent_of(class)),
        _ => Cow::Borrowed(name),
    }
}

/// The class that the name stands for where the running call is made.
pub(crate) fn scoped(name: &[u8]) -> Vec<u8> {
    caller(|class, called| scope(name, class, called).into_owned())
}

/// What PHP keeps to call later, with the class that gave it, whose private methods it may name.
#[derive(Clone)]
pub(crate) struct Kept {
    pub callable: Mixed,
    class: Rc<[u8]>,
}

impl Kept {
    /// Keeps what the running call gives.
    pub fn new(callable: Mixed) -> Self {
        Self { callable, class: caller(|class, _| Rc::from(class)) }
    }

    /// As `call_value`, from the class that gave it.
    pub fn call(&self, arguments: Vec<Mixed>) -> Option<Mixed> {
        call_from(&self.callable, arguments, &self.class, &self.class)
    }
}

/// Whether code of the class `from`, or of none, reaches what `declared_by` declares with the visibility.
#[must_use]
pub fn reaches(visibility: Visibility, declared_by: &[u8], from: &[u8]) -> bool {
    visibility == Visibility::Public
        || named_classes().is_some_and(|asked| (asked.reaches)(visibility, declared_by, from))
}

fn reaches_declared(visibility: Visibility, declared_by: &[u8], from: &[u8]) -> bool {
    let names = known();
    let (declaring, from) = (names.named(declared_by), names.named(from));
    match visibility {
        Visibility::Public => true,
        Visibility::Private => from == declaring,
        Visibility::Protected => {
            !from.is_empty() && (names.descends(&from, &declaring) || names.descends(&declaring, &from))
        }
    }
}

/// Raises PHP's warning at the text's call: the error handler takes it, or it is written to the output where
/// `error_reporting` asks for warnings.
pub fn warn(message: &str) {
    match message.strip_prefix(DEPRECATION) {
        Some(message) => raise_error(handlers::E_DEPRECATED, message),
        None => raise_error(handlers::E_WARNING, message),
    }
}

/// Raises an error of `level` at the text's call.
pub(crate) fn raise_error(level: i64, message: &str) {
    let site = SITE.get();
    // SAFETY: as in `caller`. The copy outlives what a handler then calls.
    let file = unsafe { &*site.file }.to_vec();
    handlers::report(level, message, &file, site.line);
}

/// Whether a function of the name is declared.
#[must_use]
pub fn has_function(name: &[u8]) -> bool {
    known().functions.contains_key(&folded(name))
}

/// The class of the object, or else `of`.
#[must_use]
pub fn class_of(value: &Mixed, of: &[u8]) -> Vec<u8> {
    let Mixed::Object(object) = value else {
        return of.to_vec();
    };
    if std_class::properties(object).is_some() {
        return std_class::NAME.to_vec();
    }

    named_classes().and_then(|asked| (asked.class_of)(object)).unwrap_or_else(|| of.to_vec())
}

fn declared_class(object: &Reference) -> Option<Vec<u8>> {
    let names = known();
    let key = match object.declared() {
        Some(declared) => names.interpreted.get(declared as usize),
        None => names.tables.get(&table(object.object())),
    }?;
    let written = names.classes.get(key).map(|class| &class.name).filter(|name| !name.is_empty());

    Some(written.unwrap_or(key).clone())
}

/// Whether the class has the method, whoever may call it.
#[must_use]
pub fn has_method(class: &[u8], method: &[u8]) -> bool {
    let names = known();

    let key = names.named(class);
    let found = names.classes.get(&key).and_then(|held| held.methods.get(&folded(method)));

    // A PHP# class, declared with dots, names its methods in their own case.
    found.is_some_and(|held| !key.contains(&b'.') || held.name == method)
}

/// Whether a class the program compiled declares a `__destruct`.
static COMPILED_DESTRUCTORS: AtomicBool = AtomicBool::new(false);

/// Says that a class the program compiled declares a `__destruct`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_declare_destructors() {
    COMPILED_DESTRUCTORS.store(true, Ordering::Relaxed);
}

/// Whether some class of the program declares a `__destruct`.
#[must_use]
pub fn any_destructor() -> bool {
    let names = known();

    COMPILED_DESTRUCTORS.load(Ordering::Relaxed)
        || names.classes.values().any(|held| held.methods.contains_key(b"__destruct".as_slice()))
}

/// What stands before the name of a parameter by reference in a signature.
const REFERENCE: char = '&';

/// What the class's method of the name, or the function of no class, takes of a call by name.
pub(crate) fn signature(class: &[u8], method: &[u8]) -> Option<Vec<u8>> {
    let key = [folded(class), folded(method)].join(b"::".as_slice());

    known().signatures.get(&key).cloned()
}

/// Keeps what a compiled function or method takes, for reflection.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_declare_signature(class: Text, method: Text, signature: Text) {
    let [class, method, signature] = [class, method, signature].map(std::mem::ManuallyDrop::new);
    declare_signature(&class, &method, &signature);
}

/// Keeps the parameters of the method of a class, or of the function of no class, for calls by name.
pub fn declare_signature(class: &[u8], method: &[u8], signature: &[u8]) {
    let key = [folded(class), folded(method)].join(b"::".as_slice());
    let mut names = changing();
    names.signatures.insert(key, signature.to_vec());
}

/// How a method was declared, as reflection describes it.
pub(crate) struct Reflected {
    pub(crate) name: Vec<u8>,
    pub(crate) declared_by: Vec<u8>,
    pub(crate) visibility: Visibility,
    /// Whether it takes its object first.
    pub(crate) instance: bool,
}

/// How the class's method of the name was declared.
pub(crate) fn method_declared(class: &[u8], method: &[u8]) -> Option<Reflected> {
    let names = known();
    let held = names.classes.get(&names.named(class))?.methods.get(&folded(method))?;

    Some(Reflected {
        name: held.name.clone(),
        declared_by: held.declared_by.clone(),
        visibility: held.visibility,
        instance: held.instance,
    })
}

/// The methods reflection lists for the class: its own first, then those it takes from above it, none of them a
/// parent's private one, each group by name.
pub(crate) fn methods_declared(class: &[u8]) -> Vec<Reflected> {
    let names = known();
    let key = names.named(class);
    let Some(held) = names.classes.get(&key) else {
        return Vec::new();
    };
    let mut listed: Vec<Reflected> = held
        .methods
        .values()
        .map(|method| Reflected {
            name: method.name.clone(),
            declared_by: method.declared_by.clone(),
            visibility: method.visibility,
            instance: method.instance,
        })
        .filter(|method| folded(&method.declared_by) == key || method.visibility != Visibility::Private)
        .collect();
    listed.sort_by(|left, right| {
        let own = |method: &Reflected| folded(&method.declared_by) != key;

        own(left).cmp(&own(right)).then_with(|| left.name.cmp(&right.name))
    });

    listed
}

/// Whether `call_value` of it would call something where the running call is made, as PHP's `is_callable` asks.
#[must_use]
pub fn is_callable(value: &Mixed) -> bool {
    caller(|from, called| {
        let reached = |class: &[u8], method: &[u8], on_object: bool| {
            let names = known();
            let key = names.named(class);
            let magic: &[u8] = if on_object { b"__call" } else { b"__callstatic" };
            // With no object, a method that takes one is not called.
            let takes_object =
                |held: &Class| held.methods.get(&folded(method)).is_some_and(|held| held.instance) && !on_object;
            if names.classes.get(&key).is_some_and(takes_object) {
                return false;
            }

            !matches!(names.method(&key, method, from, magic), Found::Refused(_))
        };
        let of_class = |class: &[u8], method: &[u8]| reached(&scope(class, from, called), method, false);
        match value {
            // `__call` makes no object callable itself.
            Mixed::Object(_) => {
                let names = known();
                let key = names.named(&class_of(value, b""));

                !matches!(names.method(&key, b"__invoke", from, b""), Found::Refused(_))
            }
            Mixed::String(name) => match name.windows(2).position(|pair| pair == b"::") {
                Some(at) => of_class(&name[..at], &name[at + 2..]),
                None => has_function(name),
            },
            Mixed::Array(pair) if pair.len() == 2 => {
                let (Some(holder), Some(Mixed::String(method))) = (pair.get(&Key::Word(0)), pair.get(&Key::Word(1)))
                else {
                    return false;
                };
                match &holder {
                    Mixed::Object(_) => reached(&class_of(&holder, b""), &method, true),
                    Mixed::String(class) => of_class(class, &method),
                    _ => false,
                }
            }
            _ => false,
        }
    })
}

/// Why PHP calls nothing for a value `is_callable` refuses where the running call is made.
#[must_use]
pub fn not_callable(value: &Mixed) -> String {
    let (class, method) = match value {
        Mixed::String(name) => match name.windows(2).position(|pair| pair == b"::") {
            Some(at) => (name[..at].to_vec(), name[at + 2..].to_vec()),
            None => {
                let name = String::from_utf8_lossy(name);

                return format!("function \"{name}\" not found or invalid function name");
            }
        },
        Mixed::Array(pair) if pair.len() == 2 => match (pair.get(&Key::Word(0)), pair.get(&Key::Word(1))) {
            (Some(Mixed::String(class)), Some(Mixed::String(method))) => (class.to_vec(), method.to_vec()),
            (Some(object @ Mixed::Object(_)), Some(Mixed::String(method))) => (class_of(&object, b""), method.to_vec()),
            _ => return "first array member is not a valid class name or object".to_owned(),
        },
        Mixed::Array(_) => return "array callback must have exactly two members".to_owned(),
        _ => return "no array or string given".to_owned(),
    };
    let class = scoped(&class);
    let shown = String::from_utf8_lossy(&class);
    let Some(named) = class_named(&class) else {
        return format!("class \"{shown}\" not found");
    };
    let shown = String::from_utf8_lossy(&named);
    let Some(found) = method_declared(&named, &method) else {
        return format!("class {shown} does not have a method \"{}\"", String::from_utf8_lossy(&method));
    };
    let called = format!("{shown}::{}()", String::from_utf8_lossy(&found.name));

    match found.visibility {
        Visibility::Public => format!("non-static method {called} cannot be called statically"),
        Visibility::Protected => format!("cannot access protected method {called}"),
        Visibility::Private => format!("cannot access private method {called}"),
    }
}

/// The class the class of the name extends, or nothing.
#[must_use]
pub fn parent_of(class: &[u8]) -> Vec<u8> {
    let names = known();

    names.classes.get(&names.named(class)).map_or_else(Vec::new, |class| class.parent.clone())
}

/// The name the class of the name declares, where one is declared or the program can load it.
pub(crate) fn class_named(class: &[u8]) -> Option<Vec<u8>> {
    if class.is_empty() {
        return None;
    }
    handlers::load_class(class);
    if folded(class) == folded(std_class::NAME) {
        return Some(std_class::NAME.to_vec());
    }
    let names = known();
    let held = names.classes.get(&names.named(class))?;

    Some(if held.name.is_empty() { class.to_vec() } else { held.name.clone() })
}

/// Whether the class extends or implements the other.
pub(crate) fn is_below(class: &[u8], above: &[u8]) -> bool {
    let names = known();
    let (class, above) = (names.named(class), names.named(above));

    class != above && names.descends(&class, &above)
}

/// Whether the class is declared and nothing makes its objects, as for an abstract one.
pub(crate) fn has_no_maker(class: &[u8]) -> bool {
    let names = known();

    names.classes.get(&names.named(class)).is_some_and(|held| held.make.is_none())
}

/// Whether the class declares a constructor that only its own code may call.
pub(crate) fn constructor_is_hidden(class: &[u8]) -> bool {
    let names = known();
    let held = names.classes.get(&names.named(class));
    let constructor = held.and_then(|held| held.methods.get(b"__construct".as_slice()));

    constructor.is_some_and(|method| method.visibility != Visibility::Public)
}

/// Whether the class of the first name extends or implements the one of the second, or is it where `itself` counts.
#[must_use]
pub fn extends(class: &[u8], of: &[u8], itself: bool) -> bool {
    let names = known();
    let (class, of) = (names.named(class), names.named(of));

    if class == of { itself && names.classes.contains_key(&class) } else { names.descends(&class, &of) }
}

/// The classes above the class of the name, as each declares its name, the nearest first.
#[must_use]
pub fn parents_of(class: &[u8]) -> Vec<Vec<u8>> {
    let names = known();
    let mut parents = Vec::new();
    let mut at = names.named(class);
    while let Some(parent) = names.classes.get(&at).map(|held| &held.parent).filter(|parent| !parent.is_empty()) {
        at = names.named(parent);
        parents.push(names.declared_name(&at));
    }

    parents
}

/// Each interface the class of the name implements, or takes from above it, as each declares its name.
#[must_use]
pub fn interfaces_of(class: &[u8]) -> Vec<Vec<u8>> {
    let names = known();
    let mut interfaces = Vec::new();
    names.gather(&names.named(class), &mut interfaces);

    let mut at = names.named(class);
    while let Some(parent) = names.classes.get(&at).map(|held| &held.parent).filter(|parent| !parent.is_empty()) {
        at = names.named(parent);
        interfaces.retain(|interface| *interface != at);
    }

    interfaces.iter().map(|interface| names.declared_name(interface)).collect()
}

/// The name as the class declares it.
#[must_use]
pub fn written(class: &[u8]) -> Vec<u8> {
    let names = known();
    let held = names.classes.get(&names.named(class)).filter(|held| !held.name.is_empty());

    held.map_or_else(|| class.to_vec(), |held| held.name.clone())
}

/// What `self`, `static` and `parent` give where no class holds the code.
#[must_use]
pub fn no_scope(word: &[u8]) -> Mixed {
    let why = format!("Cannot use \"{}\" when no class scope is active", String::from_utf8_lossy(word));
    // SAFETY: a failed call gives a null of its own.
    unsafe { failed(&why, &[]).take() }
}

/// The `UnhandledMatchError` of a `match` that no arm takes the value of.
///
/// # Panics
///
/// Panics where the program has no compiled `UnhandledMatchError`.
#[must_use]
pub fn unhandled_match(value: &Mixed) -> Mixed {
    let named = match value {
        Mixed::Null => "NULL".to_owned(),
        Mixed::Bool(value) => value.to_string(),
        Mixed::Int(value) => value.to_string(),
        Mixed::String(text) => format!("'{}'", String::from_utf8_lossy(text)),
        other => format!("of type {}", type_name(other)),
    };
    let message = format!("Unhandled match case {named}");
    let made = made(b"unhandledmatcherror", &message);
    assert!(made.is_some(), "{message}");

    made.unwrap_or(Mixed::Null)
}

/// Calls the method of the class as `self::` and `parent::` do: on the object of the code that calls, where the method
/// takes one.
#[must_use]
pub fn invoke_scoped(class: &[u8], method: &[u8], this: Mixed, arguments: Vec<Mixed>, from: &[u8]) -> Mixed {
    let names = known();
    let held = names.classes.get(&names.named(class)).and_then(|held| held.methods.get(&folded(method)));
    let instance = held.is_some_and(|held| held.instance) && matches!(this, Mixed::Object(_));
    drop(names);
    let arguments = if instance { std::iter::once(this).chain(arguments).collect() } else { arguments };

    invoke_static(class, method, arguments, from)
}

/// Reads a chain of entries and properties as PHP's `isset` and `??` read one: null where a step is not there. `steps`
/// holds for each step whether it reads a property, then its key or name.
#[must_use]
pub fn look(base: Mixed, steps: &[Mixed], from: &[u8]) -> Mixed {
    steps.chunks_exact(2).fold(base, |held, step| match step {
        [Mixed::Bool(true), name] => property_of(&held, name, from),
        [_, key] => entry_of(&held, key),
        _ => Mixed::Null,
    })
}

fn entry_of(held: &Mixed, key: &Mixed) -> Mixed {
    match held {
        Mixed::Array(array) => with_key(key, |key| array.get(key)).unwrap_or(Mixed::Null),
        Mixed::String(text) => {
            let at = with_key(key, |key| match key {
                Key::Word(word) => Some(*word),
                Key::Text(_) => None,
                Key::Object(_) => no_object_key(),
            });
            let length = i64::try_from(text.len()).unwrap_or(i64::MAX);
            let at = at.map(|at| if at < 0 { at + length } else { at });
            let byte = at.and_then(|at| usize::try_from(at).ok()).and_then(|at| text.get(at));

            byte.map_or(Mixed::Null, |byte| Mixed::String(Text::new(vec![*byte])))
        }
        // An object's `ArrayAccess` says whether the entry is there, and then gives it.
        Mixed::Object(_) if has_method(&class_of(held, b""), b"offsetExists") => {
            let passed = vec![held.clone(), key.clone()];
            if !invoke_method(b"offsetExists", passed.clone(), b"").to_bool() {
                return Mixed::Null;
            }
            invoke_method(b"offsetGet", passed, b"")
        }
        _ => Mixed::Null,
    }
}

/// The property of the name, where the code of `from` may read it.
fn property_of(held: &Mixed, name: &Mixed, from: &[u8]) -> Mixed {
    let (Mixed::Object(object), Mixed::String(name)) = (held, name) else {
        return Mixed::Null;
    };
    if let Some(found) = object.with_properties(|properties| properties.get(&Key::Text(name.clone()))) {
        return found.unwrap_or(Mixed::Null);
    }
    declared_property(object, name, from).unwrap_or_else(|| {
        // A property the class does not give is what its `__isset` and `__get` answer for, as `??` asks them.
        let set = overloaded::call(object, b"__isset", name, None).is_none_or(|set| set.to_bool());

        set.then(|| overloaded::call(object, b"__get", name, None)).flatten().unwrap_or(Mixed::Null)
    })
}

/// The property of the name that the class declares, where the code of `from` may read it.
fn declared_property(object: &Reference, name: &Text, from: &[u8]) -> Option<Mixed> {
    let names = known();
    let from = names.named(from);
    let readable = |class: &Class, visibility| from == folded(&class.name) || matches!(visibility, Visibility::Public);
    if let Some((_, class)) = names.interpreted_class(object) {
        let found = class.slots.iter().any(|slot| slot.name == **name && readable(class, slot.visibility));
        drop(names);

        return if found { field(object, name) } else { None };
    }
    let object = object.object();
    let class = names.tables.get(&table(object)).and_then(|held| names.classes.get(held))?;
    let found = class.fields.iter().rev().find(|field| {
        let declared = from == folded(&field.declared_by);
        field.name.as_slice() == &**name && (declared || readable(class, field.visibility))
    });

    found.map(|field| read(field.read, object))
}

/// The value with the entry the keys lead to removed, which is what PHP's `unset` of it leaves.
#[must_use]
pub fn unset_path(value: Mixed, keys: &[Mixed]) -> Mixed {
    let Some((key, rest)) = keys.split_first() else {
        return value;
    };
    let Mixed::Array(mut array) = value else {
        return value;
    };
    with_key(key, |key| {
        if rest.is_empty() {
            array.remove(key);
        } else if let Some(held) = array.get(key) {
            array.insert(key.clone(), unset_path(held, rest));
        }
    });

    Mixed::Array(array)
}

/// Gives an exception the file and line PHP sets where `new` runs, and any other value back as it is.
#[must_use]
pub fn sited(value: Mixed, file: Mixed, line: Mixed) -> Mixed {
    if is_a(&value, b"Exception") || is_a(&value, b"Error") {
        drop(invoke_method(b"__sharpSite", vec![value.clone(), file, line], b""));
    }

    value
}

/// The exception compiled code threw at the last call by name, which is no longer on its way out.
#[must_use]
pub fn thrown() -> Option<Mixed> {
    let object = crate::throw::sharp_thrown();
    // SAFETY: what compiled code raised is an object, with the holder these words take.
    (!object.is_null()).then(|| unsafe { Words { word: object.addr() as u64, tag: crate::mixed::OBJECT }.take() })
}

/// What PHP prints for the exception of a PHP class that no code catches, or nothing for any other object.
pub(crate) fn told_of(class: &str, exception: &Mixed) -> Option<String> {
    named_classes().and_then(|asked| (asked.fatal)(class, exception))
}

fn fatal(class: &str, exception: &Mixed) -> Option<String> {
    let Mixed::Object(object) = exception else {
        return None;
    };
    if !known().throws(object) {
        return None;
    }
    // A program compiles the getters only where its own code calls them, so the report reads the properties.
    let held = std_class::to_array(exception);
    let read = |name: &str| {
        let given = held.get(&Key::Text(Text::new(format!("\0*\0{name}").into_bytes())));
        given.map_or_else(String::new, |given| String::from_utf8_lossy(&crate::compiled::text(&given)).into_owned())
    };
    let (file, line, message) = (read("file"), read("line"), read("message"));
    // An error of the text itself is reported as PHP reports it where it reads the text, with no stack.
    let unread = match class {
        "ParseError" => Some("Parse error"),
        "CompileError" => Some("Fatal error"),
        _ => None,
    };
    if let Some(kind) = unread {
        return Some(format!("\n{kind}: {message} in {file} on line {line}\n"));
    }
    let said = if message.is_empty() { class.to_owned() } else { format!("{class}: {message}") };

    // The calls it keeps are private to the one of PHP's two classes it is of.
    let trace = ["Exception", "Error"].into_iter().find_map(|owner| {
        match held.get(&Key::Text(Text::new(format!("\0{owner}\0trace").into_bytes()))) {
            Some(Mixed::Array(trace)) => Some(trace),
            _ => None,
        }
    });
    let trace = crate::library::traces::told(&trace.unwrap_or_default());
    let trace = String::from_utf8_lossy(&trace);

    Some(format!(
        "\nFatal error: Uncaught {said} in {file}:{line}\nStack trace:\n{trace}\n  thrown in {file} on line {line}\n"
    ))
}

/// Puts back on its way out, as it is, the exception `thrown` took.
pub fn rethrow(exception: Mixed) {
    crate::throw::sharp_raise(Words::new(exception).word as *const c_void);
}

/// The method a compiled class declares to make an object no constructor runs on, which no code can spell.
pub const BARE: &[u8] = b"bare object";

/// What a compiled program names what makes a class's object with its constructor's arguments.
const MAKES: &[u8] = b"new object";

/// A new object of PHP's class of the name, where the program has it compiled.
#[must_use]
pub fn made(class: &[u8], message: &str) -> Option<Mixed> {
    let message = Mixed::String(Text::new(message.as_bytes().to_vec()));

    makes(class).then(|| at_call(invoke_new(class, vec![message])))
}

/// As `made`, with the exception's code.
pub(crate) fn made_coded(class: &[u8], message: &str, code: i64) -> Option<Mixed> {
    let message = Mixed::String(Text::new(message.as_bytes().to_vec()));

    makes(class).then(|| at_call(invoke_new(class, vec![message, Mixed::Int(code)])))
}

/// The exception, at the file and line of the call that runs, which a `throw` in the program's code writes itself.
fn at_call(exception: Mixed) -> Mixed {
    let site = SITE.get();
    if site.line != 0 {
        // SAFETY: as in `caller`.
        place(&exception, unsafe { &*site.file }, site.line);
    }

    exception
}

/// Writes where the exception was made.
fn place(exception: &Mixed, file: &[u8], line: i64) {
    let file = Mixed::String(Text::new(file.to_vec()));
    for (property, value) in [("file", file), ("line", Mixed::Int(line))] {
        let property = Text::new(property.as_bytes().to_vec());
        std_class::write_as(exception, &property, value, &class_of(exception, b""));
    }
}

/// Places at this line what a call compiled code makes there threw, where it has no place yet, as an `Error` the
/// runtime raised has none.
///
/// # Safety
///
/// `exception` points at the thrown object, and `file` is a text of the program's own.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_place_thrown(exception: *const c_void, file: std::mem::ManuallyDrop<Text>, line: i64) {
    if exception.is_null() {
        return;
    }
    let words = Words { word: exception.addr() as u64, tag: crate::mixed::OBJECT };
    // SAFETY: what compiled code raised is an object, whose holder stays with the code.
    let held = std::mem::ManuallyDrop::new(unsafe { words.take() });
    let Mixed::Object(object) = &*held else {
        return;
    };
    if !known().throws(object) {
        return;
    }
    let line_held = std_class::to_array(&held).get(&Key::Text(Text::new(b"\0*\0line".to_vec())));
    if line_held.is_some_and(|held| matches!(held, Mixed::Int(0))) {
        place(&held, &file, line);
    }
}

/// Whether the value is an object of the class of the name, or of one below it.
#[must_use]
pub fn is_a(value: &Mixed, class: &[u8]) -> bool {
    let Mixed::Object(object) = value else {
        return false;
    };
    if std_class::properties(object).is_some() {
        return folded(class) == folded(std_class::NAME);
    }

    named_classes().is_some_and(|asked| (asked.is_a)(object, class))
}

fn is_one_of(object: &Reference, class: &[u8]) -> bool {
    let names = known();
    let held = match object.declared() {
        Some(declared) => names.interpreted.get(declared as usize),
        None => names.tables.get(&table(object.object())),
    };

    held.is_some_and(|held| names.descends(held, &names.named(class)))
}

pub const NO_CLASS_NAME: &str = "Class name must be a valid object or a string";

#[must_use]
pub fn instance_of(value: &Mixed, class: &Mixed) -> Option<bool> {
    match class {
        Mixed::String(name) => Some(is_a(value, name.strip_prefix(b"\\").unwrap_or(name))),
        Mixed::Object(object) => {
            let names = known();
            let name = names.class_of(object).cloned();
            drop(names);

            Some(name.is_some_and(|name| is_a(value, &name)))
        }
        _ => None,
    }
}

/// Whether a class or an interface of the name is declared.
#[must_use]
pub fn knows(class: &[u8]) -> bool {
    let names = known();

    names.classes.contains_key(&names.named(class)) || names.above.contains(&folded(class))
}

#[must_use]
pub fn is_of_another(value: &Mixed, wanted: &[u8]) -> bool {
    matches!(value, Mixed::Object(_))
        && !wanted.is_empty()
        && !wanted.split(|byte| *byte == b'|').any(|class| is_a(value, class))
}

/// Throws a new object of PHP's class of the name to the compiled code that runs this, or gives false where the program
/// has no such class compiled.
#[must_use]
pub fn raise(class: &[u8], message: &str) -> bool {
    named_classes().is_some_and(|asked| (asked.raise)(class, message))
}

/// `Engine.ask` of the analysis SDK, which PHP#'s engine answers. A compiled program runs in no engine, so it throws
/// what the engine throws outside a call from mago.
///
/// # Panics
///
/// Panics where the program has no compiled `RuntimeException`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_engine_ask() -> Words {
    let message = "\\Mago\\Engine\\ask() was called outside a call from Mago";
    assert!(raise(b"runtimeexception", message), "{message}");

    Words::default()
}

/// What a call by name that can't be made gives: it throws PHP's `Error`, and takes the arguments the call gave up.
///
/// # Panics
///
/// Panics where the program has no compiled `Error`.
fn failed(message: &str, arguments: &[Words]) -> Words {
    for argument in arguments {
        // SAFETY: the caller gives one holder of each.
        drop(unsafe { argument.take() });
    }
    assert!(raise(b"error", message), "{message}");

    Words::default()
}

/// A read of a variable that may hold nothing, which gives null and PHP's warning where it does.
///
/// # Safety
///
/// `value` and `line` each point at one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_variable(
    value: &Words,
    name: std::mem::ManuallyDrop<Text>,
    file: std::mem::ManuallyDrop<Text>,
    line: *const crate::value::Slot,
) -> Words {
    if value.is_written() {
        return Words::new(value.value());
    }
    // SAFETY: the caller's contract above.
    let line = crate::compiled::int(&crate::mixed::borrowed(unsafe { &*line }));
    warn_undefined(&name, &file, line);

    Words::new(Mixed::Null)
}

/// PHP's warning for a read of a variable that holds nothing, at the file and line that read it. A read that gives no
/// name has none.
pub fn warn_undefined(name: &[u8], file: &[u8], line: i64) {
    if name.is_empty() {
        return;
    }
    let message = format!("Undefined variable ${}", String::from_utf8_lossy(name));
    calling_at(file, line, b"", b"", || warn(&message));
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_unwritten() -> Words {
    Words::unwritten()
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_is_written(value: &Words) -> bool {
    value.is_written()
}

/// Calls the function of the name.
///
/// # Panics
///
/// Panics where no function has the name.
#[must_use]
pub fn call_function(name: &[u8], arguments: &[Words]) -> Words {
    // A string may write the name from the root, as `\\App\\name`.
    let name_from_root = name.strip_prefix(b"\\").unwrap_or(name);
    let mut buffer = [0; 64];
    let grown;
    let rooted = if let Some(rooted) = buffer.get_mut(..name_from_root.len()) {
        rooted.copy_from_slice(name_from_root);
        rooted.make_ascii_lowercase();
        &*rooted
    } else {
        grown = folded(name_from_root);
        &grown
    };
    let found = known().functions.get(rooted).copied();

    match found {
        Some(callable) => run(callable, arguments),
        None => failed(&missing("function", name), arguments),
    }
}

/// Calls the static method of the class from code of the class `from`, or of no class.
///
/// # Panics
///
/// Panics where no class has the name, or it has no such method the caller reaches, nor `__callStatic`.
#[must_use]
pub fn call_static(class: &[u8], method: &[u8], arguments: &[Words], from: &[u8]) -> Words {
    handlers::load_class(class);
    let names = known();
    let found = names.method(&names.named(class), method, from, b"__callstatic");
    drop(names);

    match found {
        Found::Method(callable) => run(callable, arguments),
        Found::Magic(callable) => run(callable, &magic_arguments(method, arguments)),
        Found::Refused(why) => failed(&why, arguments),
    }
}

/// PHP's `class_alias`: whether the other name was free to stand for the class, which is declared.
#[must_use]
pub fn declare_alias(class: &[u8], alias: &[u8]) -> bool {
    let mut names = changing();
    let (class, alias) = (names.named(class), folded(alias));
    if names.classes.contains_key(&alias) || names.aliases.contains_key(&alias) {
        return false;
    }
    names.aliases.insert(alias, class);

    true
}

/// Makes an object of the class.
///
/// # Panics
///
/// Panics where no class has the name.
#[must_use]
pub fn new(class: &[u8], arguments: &[Words]) -> Words {
    handlers::load_class(class);
    let names = known();
    let found = names.classes.get(&names.named(class)).and_then(|class| class.make);
    drop(names);

    match found {
        Some(callable) => run(callable, arguments),
        // `stdClass` takes any arguments and reads none.
        None if folded(class) == folded(std_class::NAME) => {
            for argument in arguments {
                // SAFETY: the caller gives one holder of each.
                drop(unsafe { argument.take() });
            }

            Words::new(std_class::new())
        }
        None => {
            let why = format!("Class \"{}\" not found", String::from_utf8_lossy(class));

            failed(&why, arguments)
        }
    }
}

/// Whether the table has what makes objects of the class.
#[must_use]
pub fn makes(class: &[u8]) -> bool {
    let names = known();

    names.classes.get(&names.named(class)).is_some_and(|held| held.make.is_some())
}

impl Names {
    /// The folded name of the class that the name stands for. A PHP# class is declared by its name with dots, and PHP
    /// writes it with backslashes.
    fn named(&self, class: &[u8]) -> Vec<u8> {
        let key = folded(class);
        if let Some(named) = self.aliases.get(&key) {
            return named.clone();
        }
        if key.contains(&b'\\') && !self.classes.contains_key(&key) {
            let dotted: Vec<u8> = key.iter().map(|&byte| if byte == b'\\' { b'.' } else { byte }).collect();
            if self.classes.contains_key(&dotted) {
                return dotted;
            }
        }

        key
    }

    /// The closest class at or above the one of the folded name that is compiled, where PHP throws it.
    fn compiled_above(&self, key: &[u8]) -> Option<Vec<u8>> {
        let mut key = key.to_vec();
        while let Some(class) = self.classes.get(&key) {
            if class.make.is_some() && !class.interpreted {
                let throws = self.descends(&key, b"exception") || self.descends(&key, b"error");

                return throws.then(|| class.name.clone());
            }
            key.clone_from(&class.parent);
        }

        None
    }

    /// Whether the object is one of a compiled class that PHP throws.
    fn throws(&self, object: &Reference) -> bool {
        let class = object.declared().is_none().then(|| self.tables.get(&table(object.object()))).flatten();

        class.is_some_and(|class| self.descends(class, b"exception") || self.descends(class, b"error"))
    }

    /// Whether the object is an exception `Sharp` throws, which has no class of PHP's.
    fn thrown_by_sharp(&self, object: &Reference) -> bool {
        object.declared().is_none() && !self.tables.contains_key(&table(object.object()))
    }
}

/// Sends the value to the compiled code that runs this as the exception it throws, or gives false where it is no object
/// PHP throws.
#[must_use]
pub fn throw(value: Mixed) -> bool {
    let Some(thrown) = compiled_throwable(value) else {
        return false;
    };
    crate::throw::sharp_raise(Words::new(thrown).word as *const c_void);

    true
}

/// Whether the value is an exception `Sharp` throws, which has no class of PHP's.
pub(crate) fn thrown_by_sharp(value: &Mixed) -> bool {
    let Mixed::Object(object) = value else {
        return false;
    };

    known().thrown_by_sharp(object)
}

/// The object compiled code takes for what a text throws: one of a compiled class as it is, and one of a class the
/// text declares as a new object of the closest compiled class above it, with its message, code and previous one.
fn compiled_throwable(value: Mixed) -> Option<Mixed> {
    let Mixed::Object(object) = &value else {
        return None;
    };
    let names = known();
    let Some(declared) = object.declared() else {
        return (names.throws(object) || names.thrown_by_sharp(object)).then_some(value);
    };
    let held = names.interpreted.get(declared as usize)?;
    let above = names.compiled_above(held)?;
    drop(names);
    let read = |method: &[u8]| invoke_method(method, vec![value.clone()], b"");
    let previous = read(b"getPrevious");
    let previous = compiled_throwable(previous).unwrap_or(Mixed::Null);

    let made = invoke_new(&above, vec![read(b"getMessage"), read(b"getCode"), previous]);

    Some(sited(made, read(b"getFile"), read(b"getLine")))
}

/// A method PHP's `Throwable` gives, on an exception object: the one its class has, or what an exception `Sharp`
/// throws holds, which has no class of PHP's.
///
/// # Safety
///
/// `object` points at the value of an exception object, which the caller keeps, and `name` is a method's name.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_throwable_method(object: &Words, name: Text) -> Words {
    let name = std::mem::ManuallyDrop::new(name);
    let class = known().tables.contains_key(&table(object.word as *const c_void));
    if class {
        return call_method(&name, &[Words::new(object.value())], b"");
    }
    // SAFETY: an object that is of no class is an exception `Sharp` throws.
    let thrown = unsafe { &*(object.word as *const crate::throw::Exception) };
    // SAFETY: the exception's file points at its bytes.
    let answer = unsafe { thrown.answered(&name) };

    Words::new(answer.unwrap_or(Mixed::Null))
}

/// The object of a `?Throwable` argument a call by name passes, with its holder, or null.
///
/// # Panics
///
/// Panics for any other value.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_throwable_or_null(value: Words) -> *const c_void {
    // SAFETY: the caller gives one holder of the value.
    let value = unsafe { value.take() };
    let names = known();
    let throwable = match &value {
        Mixed::Null => true,
        Mixed::Object(object) => names.throws(object) || names.thrown_by_sharp(object),
        _ => false,
    };
    drop(names);
    assert!(throwable, "a value that is no Throwable is passed as one");

    Words::new(value).word as *const c_void
}

/// What PHP says of a method called on a value that is no object.
fn no_object(method: &[u8], value: &Mixed) -> String {
    let given = match value {
        Mixed::Bool(_) => "bool".to_owned(),
        value => type_name(value),
    };

    format!("Call to a member function {}() on {given}", String::from_utf8_lossy(method))
}

/// The object a method is called on, which PHP refuses where it is none before it works out the call's arguments.
///
/// # Safety
///
/// `object` points at one value.
///
/// # Panics
///
/// Panics where PHP throws and the program has no compiled `Error`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_method_target(method: Text, object: *const Words) -> Words {
    let method = std::mem::ManuallyDrop::new(method);
    // SAFETY: the caller's contract above.
    let object = unsafe { &*object }.lent();
    if !matches!(*object, Mixed::Object(_)) {
        let why = no_object(&method, &object);
        assert!(raise(b"error", &why), "{why}");

        return Words::new(Mixed::Null);
    }

    Words::new((*object).clone())
}

/// Calls the method of the class of the object, the first argument, from code of the class `from`, or of no class.
///
/// # Panics
///
/// Panics where the first argument is no object of a declared class, or its class has no such method the caller reaches,
/// nor `__call`.
#[must_use]
pub fn call_method(method: &[u8], arguments: &[Words], from: &[u8]) -> Words {
    let Some((object, rest)) = arguments.split_first() else {
        return failed(&missing("method", method), arguments);
    };
    if object.tag != crate::mixed::OBJECT {
        return failed(&no_object(method, &object.lent()), arguments);
    }
    let slot = [object.word, object.tag];
    let interpreted = match &*crate::mixed::borrowed(&slot) {
        Mixed::Object(object) => object.declared(),
        _ => None,
    };
    let table = table(object.word as *const c_void);
    let names = known();
    let class = match interpreted {
        Some(declared) => names.interpreted.get(declared as usize),
        None => names.tables.get(&table),
    };
    let Some(class) = class else {
        return failed(&missing("method", method), arguments);
    };
    // PHP calls a static method through an object of its class, and gives it no object.
    if let Some(held) = names.classes.get(class)
        && held.methods.get(&*Folded::new(method)).is_some_and(|found| !found.instance)
    {
        let name = held.name.clone();
        drop(names);
        // SAFETY: the caller gives one holder of each, and the object's is done with here.
        drop(unsafe { object.take() });

        return call_static(&name, method, rest, from);
    }
    let found = names.method(class, method, from, b"__call");
    drop(names);

    match found {
        Found::Method(callable) => run(callable, arguments),
        Found::Magic(callable) => {
            let [name, held] = magic_arguments(method, rest);

            run(callable, &[*object, name, held])
        }
        Found::Refused(why) => failed(&why, arguments),
    }
}

/// Calls the function of the name with values the caller gives up, and takes its result.
///
/// # Panics
///
/// As `call_function`.
#[must_use]
pub fn invoke_function(name: &[u8], arguments: Vec<Mixed>) -> Mixed {
    let words: Vec<_> = arguments.into_iter().map(Words::new).collect();

    // SAFETY: a declared function gives one holder of its result.
    unsafe { call_function(name, &words).take() }
}

/// Calls the static method of the class with values the caller gives up, and takes its result.
///
/// # Panics
///
/// As `call_static`.
#[must_use]
pub fn invoke_static(class: &[u8], method: &[u8], arguments: Vec<Mixed>, from: &[u8]) -> Mixed {
    let words: Vec<_> = arguments.into_iter().map(Words::new).collect();

    // SAFETY: a declared method gives one holder of its result.
    unsafe { call_static(class, method, &words, from).take() }
}

/// Calls the method of the object, the first of values the caller gives up, and takes its result.
///
/// # Panics
///
/// As `call_method`.
#[must_use]
pub fn invoke_method(method: &[u8], arguments: Vec<Mixed>, from: &[u8]) -> Mixed {
    let words: Vec<_> = arguments.into_iter().map(Words::new).collect();

    // SAFETY: a declared method gives one holder of its result.
    unsafe { call_method(method, &words, from).take() }
}

/// Calls what PHP takes as a callable, and gives nothing where the value is none.
///
/// It takes a closure or other object with `__invoke`, a function's name, `Class::method`, or a class or object and
/// a method's name.
#[must_use]
pub fn call_value(callable: &Mixed, arguments: Vec<Mixed>) -> Option<Mixed> {
    // A method is reached as the code that makes the call reaches it.
    caller(|class, called| call_from(callable, arguments, class, called))
}

/// As `call_value`, with the arguments of an array, in order, and by name for a string key.
pub(crate) fn call_value_with(callable: &Mixed, arguments: &Array) -> Option<Mixed> {
    caller(|class, called| call_with(callable, arguments, class, called))
}

/// As `call_value`, from code of the class `from`, or of none, where `static` means `called`.
#[must_use]
pub fn call_from(callable: &Mixed, arguments: Vec<Mixed>, from: &[u8], called: &[u8]) -> Option<Mixed> {
    let of_class =
        |class: &[u8], method: &[u8], arguments| invoke_static(&scope(class, from, called), method, arguments, from);
    Some(match callable {
        Mixed::Object(_) => {
            let arguments = std::iter::once(callable.clone()).chain(arguments).collect();
            invoke_method(b"__invoke", arguments, from)
        }
        Mixed::String(name) => match name.windows(2).position(|pair| pair == b"::") {
            Some(at) => of_class(&name[..at], &name[at + 2..], arguments),
            // One of PHP's own that asks which class calls it, as `array_map` does, is told of this one.
            None => calling_from(from, called, || invoke_function(name, arguments)),
        },
        Mixed::Array(pair) => {
            let holder = pair.get(&Key::Word(0))?;
            let method = text_of(&pair.get(&Key::Word(1))?, &mut |_| {});
            match holder {
                object @ Mixed::Object(_) => {
                    let arguments = std::iter::once(object).chain(arguments).collect();
                    invoke_method(&method, arguments, from)
                }
                class => of_class(&text_of(&class, &mut |_| {}), &method, arguments),
            }
        }
        _ => return None,
    })
}

/// Makes an object of the class with values the caller gives up.
///
/// # Panics
///
/// As `new`.
#[must_use]
pub fn invoke_new(class: &[u8], arguments: Vec<Mixed>) -> Mixed {
    let words: Vec<_> = arguments.into_iter().map(Words::new).collect();

    // SAFETY: what makes an object gives one holder of it.
    unsafe { new(class, &words).take() }
}

/// The class `new $class` makes: the one a string names, or an object's own. Any other value throws PHP's `Error`.
///
/// # Panics
///
/// Panics where the program has no compiled `Error`.
#[must_use]
pub fn class_to_make(class: &Mixed) -> Option<Vec<u8>> {
    match class {
        Mixed::String(name) => Some(name.strip_prefix(b"\\").unwrap_or(name).to_vec()),
        Mixed::Object(_) => Some(class_of(class, b"")),
        _ => {
            let message = "Class name must be a valid object or a string";
            assert!(raise(b"Error", message), "{message}");

            None
        }
    }
}

/// `new` of the class the first value gives, with the others, as compiled code calls it.
///
/// # Panics
///
/// Panics where the program has no compiled `Error`.
///
/// # Safety
///
/// `arguments` points at `count` values, each with a holder for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_new_of(arguments: *const Words, count: usize, from: Text) -> Words {
    let _from = std::mem::ManuallyDrop::new(from);
    // SAFETY: the caller's contract above.
    let mut given = unsafe { given(arguments, count) }.iter().map(|words| unsafe { words.take() });
    let class = given.next().unwrap_or(Mixed::Null);
    let passed: Vec<Mixed> = given.collect();

    Words::new(class_to_make(&class).map_or(Mixed::Null, |class| invoke_new(&class, passed)))
}

/// What a call by name stops with where a method is called with no object.
///
/// # Panics
///
/// Always.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_not_object() {
    panic!("a method is called on a value that is no object");
}

/// The `count` arguments at `arguments`.
///
/// # Safety
///
/// `arguments` points at `count` values, or `count` is 0.
unsafe fn given<'call>(arguments: *const Words, count: usize) -> &'call [Words] {
    if count == 0 {
        return &[];
    }

    // SAFETY: the caller's contract above.
    unsafe { std::slice::from_raw_parts(arguments, count) }
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_declare_function(name: Text, call: Call, context: *const c_void) {
    declare_function(&std::mem::ManuallyDrop::new(name), call, context);
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_declare_uses(name: Text, traits: Text) {
    let (name, traits) = (std::mem::ManuallyDrop::new(name), std::mem::ManuallyDrop::new(traits));

    changing().uses.insert(folded(&name), parted(&traits));
}

/// The traits the class or trait of the name uses itself, as each declares its name.
#[must_use]
pub fn uses_of(class: &[u8]) -> Vec<Vec<u8>> {
    known().uses.get(&folded(class)).cloned().unwrap_or_default()
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_declare_interfaces(name: Text, above: Text) {
    let (name, above) = (std::mem::ManuallyDrop::new(name), std::mem::ManuallyDrop::new(above));

    declare_interface(&name, &parted(&above));
}

fn parted(names: &[u8]) -> Vec<Vec<u8>> {
    names.split(|byte| *byte == b'|').filter(|name| !name.is_empty()).map(<[u8]>::to_vec).collect()
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_declare_class(
    name: Text,
    table: *const c_void,
    make: Option<Call>,
    context: *const c_void,
    parent: Text,
    above: Text,
) {
    let (name, parent) = (std::mem::ManuallyDrop::new(name), std::mem::ManuallyDrop::new(parent));
    let above = std::mem::ManuallyDrop::new(above);

    declare_class(&name, table, make, context, &parent, &parted(&above));
}

/// The bit of `sharp_declare_method`'s shape that says a method takes its object first.
pub const INSTANCE: u8 = 0x80;

#[unsafe(no_mangle)]
pub extern "C" fn sharp_declare_method(
    class: Text,
    method: Text,
    call: Call,
    context: *const c_void,
    // The visibility's number, with the high bit set for a method that takes its object first.
    shape: u8,
    declared_by: Text,
) {
    let (class, method) = (std::mem::ManuallyDrop::new(class), std::mem::ManuallyDrop::new(method));

    let visibility = visibility_of(shape & !INSTANCE);
    let (declared_by, instance) = (std::mem::ManuallyDrop::new(declared_by), shape & INSTANCE != 0);

    declare_method(&class, &method, call, context, visibility, &declared_by, instance);
}

/// The visibility a declaration's number says.
fn visibility_of(number: u8) -> Visibility {
    match number {
        1 => Visibility::Protected,
        2 => Visibility::Private,
        _ => Visibility::Public,
    }
}

/// The bit of `sharp_declare_constant`'s shape that says the constant is an enum's case.
pub const CASE: u8 = 0x80;

#[unsafe(no_mangle)]
pub extern "C" fn sharp_declare_constant(
    class: Text,
    name: Text,
    // The visibility's number, with the high bit set for an enum's case.
    shape: u8,
    declared_by: Text,
    call: Call,
    context: *const c_void,
) {
    let (class, name) = (std::mem::ManuallyDrop::new(class), std::mem::ManuallyDrop::new(name));
    let declared_by = std::mem::ManuallyDrop::new(declared_by);

    declare_constant(&class, &name, visibility_of(shape & !CASE), &declared_by, shape & CASE != 0, call, context);
}

/// # Safety
///
/// `fields` points at `count` fields.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_declare_fields(class: Text, fields: *const Field, count: usize) {
    let fields = if count == 0 {
        &[]
    } else {
        // SAFETY: the caller's contract above.
        unsafe { std::slice::from_raw_parts(fields, count) }
    };
    declare_fields(&std::mem::ManuallyDrop::new(class), fields);
}

/// # Safety
///
/// `arguments` points at `count` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_call_function(name: Text, arguments: *const Words, count: usize) -> Words {
    // SAFETY: the caller's contract above.
    call_function(&std::mem::ManuallyDrop::new(name), unsafe { given(arguments, count) })
}

/// Calls what the first value is, with the others, from code of the class `from`, or throws PHP's `Error`.
///
/// # Safety
///
/// `arguments` points at `count` values, the callee first, each holder of which this takes.
///
/// # Panics
///
/// Panics where the program has no compiled `Error`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_call_value(arguments: *const Words, count: usize, from: Text) -> Words {
    let from = std::mem::ManuallyDrop::new(from);
    // SAFETY: the caller's contract above.
    let mut given = unsafe { given(arguments, count) }.iter().map(|words| unsafe { words.take() });
    let callee = given.next().unwrap_or(Mixed::Null);
    let passed: Vec<Mixed> = given.collect();
    declare_library();

    Words::new(call_from(&callee, passed, &from, &from).unwrap_or_else(|| {
        let why = format!("Value of type {} is not callable", type_name(&callee));
        assert!(raise(b"error", &why), "{why}");

        Mixed::Null
    }))
}

thread_local! {
    /// The parameters the next call by name gives nothing, a bit for each place, as its arguments are by name.
    static GAPS: Cell<u64> = const { Cell::new(0) };
    /// The same of the call whose wrapper runs now.
    static TAKEN_GAPS: Cell<u64> = const { Cell::new(0) };
}

/// The parameters the call by name that now starts gives nothing, a bit for each place. An interpreted function takes
/// them as it starts.
#[must_use]
pub fn take_gaps() -> u64 {
    GAPS.take()
}

/// The parameters the call that runs a wrapper gave nothing, which take their defaults.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_arguments_gaps() -> i64 {
    TAKEN_GAPS.take().cast_signed()
}

/// Whether the wrapper's parameter at the place takes its default.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_arguments_left(gaps: i64, place: i64) -> bool {
    (0..64).contains(&place) && gaps & (1 << place) != 0
}

/// A call of a value whose arguments spread an array: in order, and by name for a string key.
///
/// # Safety
///
/// `callee` and `arguments` each point at one value.
///
/// # Panics
///
/// Panics where PHP throws and the program has no compiled `Error`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_call_spread(callee: *const Words, arguments: *const Words, from: Text) -> Words {
    let from = std::mem::ManuallyDrop::new(from);
    // SAFETY: the caller's contract above.
    let [callee, arguments] = [callee, arguments].map(|held| unsafe { &*held });
    let callee = (*callee.lent()).clone();
    let Mixed::Array(arguments) = (*arguments.lent()).clone() else {
        return Words::new(Mixed::Null);
    };

    Words::new(call_spread(&callee, &arguments, &from))
}

/// `new` of a class by name, whose arguments the call names or spreads.
///
/// # Safety
///
/// Both point at a value of any type.
///
/// # Panics
///
/// Panics where PHP throws and the program has no compiled `Error`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_new_spread(class: *const Words, arguments: *const Words) -> Words {
    // SAFETY: the caller's contract above.
    let [class, arguments] = [class, arguments].map(|held| unsafe { &*held });
    let (Some(class), Mixed::Array(arguments)) = (class_to_make(&class.lent()), (*arguments.lent()).clone()) else {
        return Words::new(Mixed::Null);
    };

    Words::new(invoke_new_spread(&class, &arguments))
}

/// Calls the value with the arguments of an array, as `...` passes them.
///
/// # Panics
///
/// Panics for a value that is not callable in a program that holds no `Error` to throw.
#[must_use]
pub fn call_spread(callee: &Mixed, arguments: &Array, from: &[u8]) -> Mixed {
    declare_library();

    call_with(callee, arguments, from, from).unwrap_or_else(|| {
        let why = format!("Value of type {} is not callable", type_name(callee));
        assert!(raise(b"error", &why), "{why}");

        Mixed::Null
    })
}

/// `new` of the class with the arguments of an array, in order, and by name for a string key. Gives `null` where PHP
/// throws for them, which this then has.
#[must_use]
pub fn invoke_new_spread(class: &[u8], arguments: &Array) -> Mixed {
    let passed = if arguments.iter().all(|(key, _)| matches!(key, Key::Word(_))) {
        arguments.iter().map(|(_, value)| value).collect()
    } else {
        // The constructor's signature is kept under the class's declared name, which a file it runs declares.
        handlers::load_class(class);
        let declared = known().named(class);
        // A compiled class's signature is kept as its maker's, and any other's as its constructor's.
        let method = if signature(&declared, MAKES).is_some() { MAKES } else { b"__construct" };
        let mut constructor = Array::new();
        constructor.insert(Key::Word(0), Mixed::String(Text::new(declared)));
        constructor.insert(Key::Word(1), Mixed::String(Text::new(method.to_vec())));
        match by_name(&Mixed::Array(constructor), arguments) {
            Some(passed) => passed,
            None => return Mixed::Null,
        }
    };
    let made = invoke_new(class, passed);
    // What calls no wrapper takes none of them.
    GAPS.set(0);

    made
}

/// Calls the value with the arguments of an array, in order, and by name for a string key. Gives none where the value
/// is not callable, and `null` where PHP throws for the arguments, which this then has.
#[must_use]
pub fn call_with(callee: &Mixed, arguments: &Array, from: &[u8], bound: &[u8]) -> Option<Mixed> {
    let passed = if arguments.iter().all(|(key, _)| matches!(key, Key::Word(_))) {
        arguments.iter().map(|(_, value)| value).collect()
    } else {
        match by_name(callee, arguments) {
            Some(passed) => passed,
            None => return Some(Mixed::Null),
        }
    };
    let returned = call_from(callee, passed, from, bound);
    // What calls no wrapper takes none of them.
    GAPS.set(0);

    returned
}

/// The places at which what the value calls takes its argument by reference, a bit for each.
pub(crate) fn references(callee: &Mixed) -> u64 {
    let signature = named_by(callee).and_then(|(class, method)| signature_reached(class, &method));
    let lines = signature.iter().flat_map(|signature| signature.split(|&byte| byte == b'\n').skip(1));

    lines.take(64).enumerate().filter(|(_, line)| line.starts_with(b"&")).map(|(at, _)| 1 << at).sum()
}

/// As `references`, for a call in compiled code.
///
/// # Safety
///
/// `callee` points at a value, which the caller keeps.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_references(callee: *const Words) -> i64 {
    // SAFETY: the caller's contract above.
    let callee = unsafe { &*callee };

    references(&callee.lent()).cast_signed()
}

/// What the class's method of the name takes of a call by name, as it or the nearest class above it declares it.
fn signature_reached(mut class: Vec<u8>, method: &[u8]) -> Option<Vec<u8>> {
    loop {
        let key = [folded(&class), folded(method)].join(b"::".as_slice());
        let names = known();
        if let Some(signature) = names.signatures.get(&key) {
            return Some(signature.clone());
        }
        let parent = names.classes.get(&folded(&class)).map(|held| held.parent.clone());
        class = parent.filter(|parent| !parent.is_empty())?;
    }
}

/// The class of the closure `f(...)` makes, whose first kept value is what it calls.
pub const FIRST_CLASS: &[u8] = b"Closure@callable";

/// What the closure of a name calls.
fn what_it_calls(object: &Reference) -> Option<Mixed> {
    let kept = object.kept()?;
    let mut named = kept.take()?;
    let mut called = None;
    named.values(&mut |value| {
        called.get_or_insert_with(|| value.clone());
    });
    kept.set(Some(named));

    called
}

/// The class and the method a value calls, with no class for a function.
pub(crate) fn named_by(callee: &Mixed) -> Option<(Vec<u8>, Vec<u8>)> {
    let text = |value: &Mixed| text_of(value, &mut |_| {}).to_vec();

    Some(match callee {
        Mixed::Object(object) => {
            let class = class_of(callee, b"");
            if class == FIRST_CLASS {
                return named_by(&what_it_calls(object)?);
            }

            (class, b"__invoke".to_vec())
        }
        Mixed::String(name) => match name.windows(2).position(|pair| pair == b"::") {
            Some(at) => (name[..at].to_vec(), name[at + 2..].to_vec()),
            None => (Vec::new(), name.to_vec()),
        },
        Mixed::Array(pair) => {
            let holder = pair.get(&Key::Word(0))?;
            let class = match &holder {
                Mixed::Object(_) => class_of(&holder, b""),
                class => text(class),
            };

            (class, text(&pair.get(&Key::Word(1))?))
        }
        _ => (Vec::new(), Vec::new()),
    })
}

/// The arguments in the order of what the value calls, or none where PHP throws for them, which this then has.
fn by_name(callee: &Mixed, arguments: &Array) -> Option<Vec<Mixed>> {
    let (class, method) = named_by(callee)?;
    let library = || {
        let signature = crate::library::signature(&method)?;

        class.is_empty().then_some(signature)
    };
    let Some(signature) = signature_reached(class.clone(), &method).or_else(library) else {
        let separator: &[u8] = if class.is_empty() { b"" } else { b"::" };
        let asked = [class, separator.to_vec(), method].concat();
        let why = format!("A call of {}() that names an argument is not answered yet", String::from_utf8_lossy(&asked));
        assert!(raise(b"error", &why), "{why}");

        return None;
    };
    let ordered = crate::spread::ordered(&signature, arguments)?;
    let lines = || signature.split(|&byte| byte == b'\n');
    let gathers = lines().next_back().is_some_and(|line| line.starts_with(b"..."));
    let fixed = i64::try_from(lines().count().saturating_sub(1 + usize::from(gathers))).unwrap_or(0);
    let highest = (0..fixed).rev().find(|&at| ordered.get(&Key::Word(at)).is_some());
    let rest = match ordered.get(&Key::Word(fixed)) {
        Some(Mixed::Array(rest)) if gathers => rest.iter().map(|(_, value)| value).collect(),
        _ => Vec::new(),
    };
    let held = if rest.is_empty() { highest.map_or(0, |at| at + 1) } else { fixed };
    let mut passed = Vec::with_capacity(usize::try_from(held).unwrap_or(0) + rest.len());
    let mut gaps = 0u64;
    for at in 0..held {
        match ordered.get(&Key::Word(at)) {
            Some(value) => passed.push(value),
            // `ordered` has refused a parameter with no default that is given nothing.
            None if at < 64 => {
                gaps |= 1 << at;
                passed.push(Mixed::Null);
            }
            None => {
                let why = format!("{}(): Argument #{} not passed", String::from_utf8_lossy(&method), at + 1);
                assert!(raise(b"argumentcounterror", &why), "{why}");

                return None;
            }
        }
    }
    passed.extend(rest);
    GAPS.set(gaps);

    Some(passed)
}

/// # Safety
///
/// `arguments` points at `count` values, the object first.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_call_method(name: Text, arguments: *const Words, count: usize, from: Text) -> Words {
    let (name, from) = (std::mem::ManuallyDrop::new(name), std::mem::ManuallyDrop::new(from));

    // SAFETY: the caller's contract above.
    call_method(&name, unsafe { given(arguments, count) }, &from)
}

/// # Safety
///
/// `arguments` points at `count` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_call_static(
    class: Text,
    method: Text,
    arguments: *const Words,
    count: usize,
    from: Text,
) -> Words {
    let (class, method) = (std::mem::ManuallyDrop::new(class), std::mem::ManuallyDrop::new(method));
    let from = std::mem::ManuallyDrop::new(from);

    // SAFETY: the caller's contract above.
    call_static(&class, &method, unsafe { given(arguments, count) }, &from)
}

/// # Safety
///
/// `arguments` points at `count` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_new(class: Text, arguments: *const Words, count: usize) -> Words {
    // SAFETY: the caller's contract above.
    new(&std::mem::ManuallyDrop::new(class), unsafe { given(arguments, count) })
}

/// `new` of a built-in class as compiled code calls it, which no scope changes.
///
/// # Safety
///
/// As [`sharp_new`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_new_built_in(
    class: Text,
    arguments: *const Words,
    count: usize,
    _from: *const u8,
) -> Words {
    // SAFETY: the caller's contract above.
    new(&std::mem::ManuallyDrop::new(class), unsafe { given(arguments, count) })
}
