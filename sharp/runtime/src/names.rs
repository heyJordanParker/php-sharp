//! What finds a function, a class and a class's methods by name.
//!
//! Compiled code and interpreted code call each other through it. Compiled code declares its own when the program starts, and `eval` and `include` add theirs.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::LazyLock;
use std::sync::PoisonError;
use std::sync::RwLock;

use crate::mixed::Mixed;
use crate::value::Reference;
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

/// Who may read a property.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    Public,
    Protected,
    Private,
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
}

struct Declaration {
    name: Vec<u8>,
    declared_by: Vec<u8>,
    visibility: Visibility,
    read: Read,
}

#[derive(Default)]
struct Class {
    /// The name as the class declares it.
    name: Vec<u8>,
    fields: Vec<Declaration>,
    make: Option<Callable>,
    methods: HashMap<Vec<u8>, Callable>,
}

#[derive(Default)]
struct Names {
    functions: HashMap<Vec<u8>, Callable>,
    classes: HashMap<Vec<u8>, Class>,
    /// The class whose objects hold each table, by the table's address.
    tables: HashMap<usize, Vec<u8>>,
    /// The classes the interpreter runs, whose objects all hold one table, so each object says its class by its place
    /// here.
    interpreted: Vec<Vec<u8>>,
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
pub fn declare_class(name: &[u8], table: *const c_void, make: Option<Call>, context: *const c_void) {
    let mut names = NAMES.write().unwrap_or_else(PoisonError::into_inner);
    let key = folded(name);
    names.tables.insert(table.addr(), key.clone());
    let held = names.classes.entry(key).or_default();
    held.name = name.to_vec();
    held.make = make.map(|call| Callable { call, context });
}

/// Declares a class the interpreter runs, and gives what its objects say their class by.
///
/// # Panics
///
/// Panics past four billion declarations.
pub fn declare_interpreted(name: &[u8]) -> u32 {
    let mut names = NAMES.write().unwrap_or_else(PoisonError::into_inner);
    let key = folded(name);
    let declared = u32::try_from(names.interpreted.len()).unwrap_or_else(|_| panic!("too many classes are declared"));
    names.interpreted.push(key.clone());
    names.classes.entry(key).or_default().name = name.to_vec();

    declared
}

/// Declares what makes objects of a declared class.
pub fn declare_maker(class: &[u8], make: Call, context: *const c_void) {
    let mut names = NAMES.write().unwrap_or_else(PoisonError::into_inner);
    names.classes.entry(folded(class)).or_default().make = Some(Callable { call: make, context });
}

/// Declares a method of a class, static or not.
pub fn declare_method(class: &[u8], method: &[u8], call: Call, context: *const c_void) {
    let mut names = NAMES.write().unwrap_or_else(PoisonError::into_inner);
    let held = names.classes.entry(folded(class)).or_default();
    held.methods.insert(folded(method), Callable { call, context });
}

/// Declares the properties of a declared class, in PHP's order.
pub fn declare_fields(class: &[u8], fields: &[Field]) {
    let declarations = fields.iter().map(|field| Declaration {
        name: field.name.to_vec(),
        declared_by: field.declared_by.to_vec(),
        visibility: field.visibility,
        read: field.read,
    });
    let mut names = NAMES.write().unwrap_or_else(PoisonError::into_inner);
    names.classes.entry(folded(class)).or_default().fields = declarations.collect();
}

/// The address of the table the object holds after its count.
fn table(object: *const c_void) -> usize {
    let header = object.cast::<*const c_void>();
    // SAFETY: the table follows the count.
    let table = unsafe { header.add(1) };
    // SAFETY: the object lives while the caller holds it.
    unsafe { table.read() }.addr()
}

/// The class and the properties of an object of a declared class, none for any other.
#[must_use]
pub fn shape(object: &Reference) -> Option<Shape> {
    let object = object.object();
    let names = NAMES.read().unwrap_or_else(PoisonError::into_inner);
    let class = names.classes.get(names.tables.get(&table(object))?)?;
    let properties = class.fields.iter().map(|field| Property {
        name: field.name.clone(),
        visibility: field.visibility,
        declared_by: field.declared_by.clone(),
        value: read(field.read, object),
    });

    Some(Shape { class: class.name.clone(), properties: properties.collect() })
}

fn read(field: Read, object: *const c_void) -> Mixed {
    // SAFETY: the field was declared for objects of this class.
    let words = unsafe { field(object) };

    // SAFETY: reading a property gives one holder of its value.
    unsafe { words.take() }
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
    let interpreted = object.and_then(|object| {
        let slot = [object.word, object.tag];
        match &*crate::mixed::borrowed(&slot) {
            Mixed::Object(object) => object.declared(),
            _ => None,
        }
    });
    let table = object.map(|object| table(object.word as *const c_void));
    let names = NAMES.read().unwrap_or_else(PoisonError::into_inner);
    let class = match interpreted {
        Some(declared) => names.interpreted.get(declared as usize),
        None => table.and_then(|table| names.tables.get(&table)),
    };
    let class = class.and_then(|class| names.classes.get(class));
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

/// Calls the method of the object, the first of values the caller gives up, and takes its result.
///
/// # Panics
///
/// As `call_method`.
#[must_use]
pub fn invoke_method(method: &[u8], arguments: Vec<Mixed>) -> Mixed {
    let words: Vec<_> = arguments.into_iter().map(Words::new).collect();

    // SAFETY: a declared method gives one holder of its result.
    unsafe { call_method(method, &words).take() }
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
pub extern "C" fn sharp_declare_class(name: Text, table: *const c_void, make: Option<Call>, context: *const c_void) {
    declare_class(&std::mem::ManuallyDrop::new(name), table, make, context);
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_declare_method(class: Text, method: Text, call: Call, context: *const c_void) {
    let (class, method) = (std::mem::ManuallyDrop::new(class), std::mem::ManuallyDrop::new(method));

    declare_method(&class, &method, call, context);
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
