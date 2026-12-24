//! What finds a function, a class and a class's methods by name.
//!
//! Compiled code and interpreted code call each other through it. Compiled code declares its own when the program starts, and `eval` and `include` add theirs.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::LazyLock;
use std::sync::PoisonError;
use std::sync::RwLock;

use crate::mixed::Mixed;
use crate::value::Text;

/// A value of any type as a slot holds it, with its holder.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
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

#[derive(Default)]
struct Class {
    make: Option<Callable>,
    methods: HashMap<Vec<u8>, Callable>,
}

#[derive(Default)]
struct Names {
    functions: HashMap<Vec<u8>, Callable>,
    classes: HashMap<Vec<u8>, Class>,
    /// The class whose objects hold each table, by the table's address.
    tables: HashMap<usize, Vec<u8>>,
}

static NAMES: LazyLock<RwLock<Names>> = LazyLock::new(RwLock::default);

/// PHP finds a function, a class and a method without the case of ASCII letters.
fn folded(name: &[u8]) -> Vec<u8> {
    name.to_ascii_lowercase()
}

/// Declares a function, which replaces one of the same name.
pub fn declare_function(name: &[u8], call: Call, context: *const c_void) {
    let mut names = NAMES.write().unwrap_or_else(PoisonError::into_inner);
    names.functions.insert(folded(name), Callable { call, context });
}

/// Declares a class, whose objects hold `table`, and which `make` makes objects of.
pub fn declare_class(name: &[u8], table: *const c_void, make: Call, context: *const c_void) {
    let mut names = NAMES.write().unwrap_or_else(PoisonError::into_inner);
    let name = folded(name);
    names.tables.insert(table.addr(), name.clone());
    let held = names.classes.entry(name).or_default();
    held.make = Some(Callable { call: make, context });
}

/// Declares a method of a class, static or not.
pub fn declare_method(class: &[u8], method: &[u8], call: Call, context: *const c_void) {
    let mut names = NAMES.write().unwrap_or_else(PoisonError::into_inner);
    let held = names.classes.entry(folded(class)).or_default();
    held.methods.insert(folded(method), Callable { call, context });
}

fn run(callable: Callable, arguments: &[Words]) -> Words {
    // SAFETY: the function was declared with this context, and the arguments are the caller's to give.
    unsafe { (callable.call)(callable.context, arguments.as_ptr(), arguments.len()) }
}

fn missing(what: &str, name: &[u8]) -> ! {
    panic!("Call to undefined {what} {}()", String::from_utf8_lossy(name))
}

/// Calls the function of the name.
///
/// # Panics
///
/// Panics where no function has the name.
pub fn call_function(name: &[u8], arguments: &[Words]) -> Words {
    let found = NAMES.read().unwrap_or_else(PoisonError::into_inner).functions.get(&folded(name)).copied();

    run(found.unwrap_or_else(|| missing("function", name)), arguments)
}

/// Calls the static method of the class.
///
/// # Panics
///
/// Panics where no class has the name, or it has no such method.
pub fn call_static(class: &[u8], method: &[u8], arguments: &[Words]) -> Words {
    let names = NAMES.read().unwrap_or_else(PoisonError::into_inner);
    let found = names.classes.get(&folded(class)).and_then(|class| class.methods.get(&folded(method))).copied();
    drop(names);

    run(found.unwrap_or_else(|| missing("method", &[class, b"::", method].concat())), arguments)
}

/// Makes an object of the class.
///
/// # Panics
///
/// Panics where no class has the name.
pub fn new(class: &[u8], arguments: &[Words]) -> Words {
    let found =
        NAMES.read().unwrap_or_else(PoisonError::into_inner).classes.get(&folded(class)).and_then(|class| class.make);

    run(found.unwrap_or_else(|| missing("class", class)), arguments)
}

/// Calls the method of the class of the object, the first argument.
///
/// # Panics
///
/// Panics where the first argument is no object of a declared class, or its class has no such method.
pub fn call_method(method: &[u8], arguments: &[Words]) -> Words {
    let object = arguments.first().filter(|first| first.tag == crate::mixed::OBJECT);
    let table = object.map(|object| {
        // An object's word points at its count, then at its table.
        let header = object.word as *const *const c_void;
        // SAFETY: the table follows the count.
        let table = unsafe { header.add(1) };
        // SAFETY: the object lives while the caller holds it.
        unsafe { table.read() }.addr()
    });
    let names = NAMES.read().unwrap_or_else(PoisonError::into_inner);
    let class = table.and_then(|table| names.tables.get(&table)).and_then(|class| names.classes.get(class));
    let found = class.and_then(|class| class.methods.get(&folded(method))).copied();
    drop(names);

    run(found.unwrap_or_else(|| missing("method", method)), arguments)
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
pub fn invoke_static(class: &[u8], method: &[u8], arguments: Vec<Mixed>) -> Mixed {
    let words: Vec<_> = arguments.into_iter().map(Words::new).collect();

    // SAFETY: a declared method gives one holder of its result.
    unsafe { call_static(class, method, &words).take() }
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
pub extern "C" fn sharp_declare_class(name: Text, table: *const c_void, make: Call, context: *const c_void) {
    declare_class(&std::mem::ManuallyDrop::new(name), table, make, context);
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_declare_method(class: Text, method: Text, call: Call, context: *const c_void) {
    let (class, method) = (std::mem::ManuallyDrop::new(class), std::mem::ManuallyDrop::new(method));

    declare_method(&class, &method, call, context);
}

/// # Safety
///
/// `arguments` points at `count` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_call_function(name: Text, arguments: *const Words, count: usize) -> Words {
    // SAFETY: the caller's contract above.
    call_function(&std::mem::ManuallyDrop::new(name), unsafe { given(arguments, count) })
}

/// # Safety
///
/// `arguments` points at `count` values, the object first.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_call_method(name: Text, arguments: *const Words, count: usize) -> Words {
    // SAFETY: the caller's contract above.
    call_method(&std::mem::ManuallyDrop::new(name), unsafe { given(arguments, count) })
}

/// # Safety
///
/// `arguments` points at `count` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_call_static(class: Text, method: Text, arguments: *const Words, count: usize) -> Words {
    let (class, method) = (std::mem::ManuallyDrop::new(class), std::mem::ManuallyDrop::new(method));

    // SAFETY: the caller's contract above.
    call_static(&class, &method, unsafe { given(arguments, count) })
}

/// # Safety
///
/// `arguments` points at `count` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_new(class: Text, arguments: *const Words, count: usize) -> Words {
    // SAFETY: the caller's contract above.
    new(&std::mem::ManuallyDrop::new(class), unsafe { given(arguments, count) })
}
