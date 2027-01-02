//! The values compiled code and a Rust function pass each other.
//!
//! Each is one pointer to a counted object that starts with the header compiled code writes, so a call copies no text and
//! no list, and counts its holders as compiled code does. A function takes each as a holder of its own, and gives one back.

use std::any::Any;
use std::any::TypeId;
use std::cell::Cell;
use std::cell::OnceCell;
use std::ffi::c_void;
use std::hash::BuildHasher;
use std::marker::PhantomData;
use std::mem::ManuallyDrop;
use std::mem::offset_of;
use std::ops::Deref;
use std::ops::DerefMut;
use std::ops::Range;
use std::ptr::NonNull;
use std::sync::LazyLock;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicI64;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::sync::atomic::fence;

use crate::any::boxed;
use crate::cycles::Each;
use crate::cycles::Visit;
use crate::cycles::sharp_cycle_forget;
use crate::cycles::sharp_cycle_root;
use crate::json::Described;
use crate::layout::Layout;
use crate::mixed::ARRAYS;
use crate::mixed::Mixed;
use crate::mixed::counted_slot;
use crate::mixed::slot_can_cycle;
use crate::number::few_digits;
use crate::number::float_text;
use crate::number::short_text;
use crate::parallel;
use crate::shared::SHARED;

/// The count from which an object is never freed: compiled code starts each such object at `1 << 62`.
const LASTING: i64 = 1 << 61;

/// The bit of the count that says the collector holds the object as a root, so it is not kept twice. It counts no
/// holder. Compiled code leaves it out as it asks whether an object lost its last one.
const BUFFERED: i64 = 1 << 60;

/// The bit of the count that says the object is app state, which the threads of an app share, so no collection looks at
/// it. It counts no holder.
const APP: i64 = 1 << 59;

/// The bits of the count that count no holder.
const MARKS: i64 = BUFFERED | APP;

/// Whether one thread alone holds every object, so a count of holders needs no atomic write.
///
/// libstdc++'s `shared_ptr` counts so in a program with one thread. A console program's `main` sets it, and
/// [`crate::parallel::each`] clears it while its threads run. No other program sets it.
#[unsafe(export_name = "sharp_alone")]
pub static SHARP_ALONE: AtomicBool = AtomicBool::new(false);

/// The start of every object, as compiled code lays it out.
#[repr(C)]
pub struct Header {
    pub(crate) holders: AtomicI64,
    /// An object of [`Tables`] stands on the table that says how the collector sees it now.
    pub(crate) table: Cell<&'static Table>,
}

impl Header {
    /// The count of holders. It loads with `Acquire`, so a holder that finds itself the only one sees every read the
    /// last other holder made before it let go.
    pub(crate) fn holders(&self) -> i64 {
        self.holders.load(Ordering::Acquire) & !MARKS
    }

    /// Whether the collector holds the object as a root.
    pub(crate) fn buffered(&self) -> bool {
        self.holders.load(Ordering::Relaxed) & BUFFERED != 0
    }

    /// Whether the object is never freed, as what the source writes is, and a collection of constants.
    pub(crate) fn lasts(&self) -> bool {
        self.holders.load(Ordering::Relaxed) >= LASTING
    }

    /// Whether the object is app state.
    pub(crate) fn app(&self) -> bool {
        self.holders.load(Ordering::Relaxed) & APP != 0
    }

    /// Makes the object app state, and says whether it was not yet. What is never freed stays as it is, since no thread
    /// writes its count.
    pub(crate) fn share(&self) -> bool {
        let held = self.holders.load(Ordering::Relaxed);

        held < LASTING && held & APP == 0 && self.holders.fetch_or(APP, Ordering::Relaxed) & APP == 0
    }

    /// Says whether the collector holds the object as a root.
    pub(crate) fn buffer(&self, buffered: bool) {
        if SHARP_ALONE.load(Ordering::Relaxed) {
            let held = self.holders.load(Ordering::Relaxed);
            self.holders.store(if buffered { held | BUFFERED } else { held & !BUFFERED }, Ordering::Relaxed);

            return;
        }
        // Other threads may count its holders now, so the bit alone changes.
        if buffered {
            self.holders.fetch_or(BUFFERED, Ordering::Relaxed);
        } else {
            self.holders.fetch_and(!BUFFERED, Ordering::Relaxed);
        }
    }

    /// Counts `holders` more, or fewer, and gives how many there are then. Any thread may count.
    fn count(&self, holders: i64) -> i64 {
        // A text the source writes and a case are never freed, so no thread writes their counts.
        let held = self.holders.load(Ordering::Relaxed);
        if held >= LASTING {
            return held & !MARKS;
        }
        if SHARP_ALONE.load(Ordering::Relaxed) {
            self.holders.store(held + holders, Ordering::Relaxed);

            return (held + holders) & !MARKS;
        }
        if holders > 0 {
            return (self.holders.fetch_add(holders, Ordering::Relaxed) + holders) & !MARKS;
        }
        let left = (self.holders.fetch_add(holders, Ordering::Release) + holders) & !MARKS;
        if left == 0 {
            // What frees the object sees every write its other holders made.
            fence(Ordering::Acquire);
        }

        left
    }
}

/// The first entries of an object's table, which free it and visit what it holds. A class's methods follow.
#[repr(C)]
pub(crate) struct Table {
    pub(crate) free: unsafe extern "C" fn(NonNull<Header>),
    /// None for an object that takes part in no cycle.
    pub(crate) visit: Option<Visit>,
    /// 1 where each object holds its `Number` after its header, and 0 where none has one.
    pub(crate) numbered: usize,
    /// What `Json.encode` writes for the object, or none for one it does not write.
    pub(crate) json: Option<&'static Described>,
    /// How the object is compared as a key, or none for one that is its own key alone.
    pub(crate) keyed: Option<&'static Keying>,
    /// The address of the `string` that is the object's class value, which compiled code reads for `Class.of`, or 0
    /// for an object of no class of the program.
    pub(crate) value: usize,
    /// Frees the object while a `parallel()` runs: compiled code's copy that counts atomically.
    pub(crate) shared: unsafe extern "C" fn(NonNull<Header>),
}

impl Table {
    /// The table of the object that stands where a freed cycle held another.
    pub(crate) const NOTHING: Self =
        Self { free: Self::keep, visit: None, numbered: 0, json: None, keyed: None, value: 0, shared: Self::keep };

    unsafe extern "C" fn keep(_: NonNull<Header>) {}
}

pub const HEADER: Layout = Layout {
    name: "header",
    offsets: &[offset_of!(Header, holders), offset_of!(Header, table)],
    size: Some(size_of::<Header>()),
};

pub const TABLE: Layout = Layout {
    name: "table",
    offsets: &[
        offset_of!(Table, free),
        offset_of!(Table, visit),
        offset_of!(Table, numbered),
        offset_of!(Table, json),
        offset_of!(Table, keyed),
        offset_of!(Table, value),
        offset_of!(Table, shared),
    ],
    size: Some(size_of::<Table>()),
};

/// The tables of an object that can be in a cycle only once it holds an array or an object, as PHP's array is. It
/// stands on one of them, so compiled code asks nothing more of an object the collector need not record.
pub(crate) struct Tables {
    /// It never held one, so no collection looks at it.
    green: Table,
    /// It can be in a cycle.
    colored: Table,
    /// The collector holds it already, so losing another holder costs nothing.
    buffered: Table,
}

impl Tables {
    pub(crate) const fn of<T>(visit: Visit) -> Self
    where
        T: Body,
    {
        Self {
            green: Table {
                free: Object::<T>::drop_box,
                visit: None,
                numbered: 0,
                json: None,
                keyed: None,
                value: 0,
                shared: Object::<T>::drop_box,
            },
            colored: Table {
                free: Object::<T>::free,
                visit: Some(visit),
                numbered: 0,
                json: None,
                keyed: None,
                value: 0,
                shared: Object::<T>::free,
            },
            buffered: Table {
                free: Object::<T>::free,
                visit: None,
                numbered: 0,
                json: None,
                keyed: None,
                value: 0,
                shared: Object::<T>::free,
            },
        }
    }

    /// The table a colored object of these stands on while the collector holds it.
    pub(crate) fn buffer(&'static self, table: &Table) -> Option<&'static Table> {
        std::ptr::eq(table, &raw const self.colored).then_some(&self.buffered)
    }

    /// The table it stands on again once the collector looks at it.
    pub(crate) fn take_back(&'static self, table: &Table) -> Option<&'static Table> {
        std::ptr::eq(table, &raw const self.buffered).then_some(&self.colored)
    }
}

/// A `Map` of any PHP value, which holds the entries of PHP's array.
static ENTRIES: Tables = Tables::of::<Entries>(visit_entries);

/// The table an object stands on once the collector holds it, for one that has such a table.
pub(crate) fn recorded(table: &Table) -> Option<&'static Table> {
    ENTRIES.buffer(table).or_else(|| ARRAYS.buffer(table)).or_else(|| SHARED.buffer(table))
}

/// Whether PHP's `gc_collect_cycles` counts the object. It counts no shared value, and a PHP array once, although one
/// whose keys are its own is the array and then its table.
///
/// # Safety
///
/// `object` is live, and nothing else reads or writes it now.
pub(crate) unsafe fn counted_as_freed(object: NonNull<Header>) -> bool {
    // SAFETY: the caller's contract above.
    let table = unsafe { object.as_ref() }.table.get();
    if std::ptr::eq(table, &raw const SHARED.colored) {
        return false;
    }
    // SAFETY: only an `Array` stands on this table, and the caller's contract above.
    !(std::ptr::eq(table, &raw const ARRAYS.colored) && unsafe { crate::mixed::stands_over_a_table(object) })
}

/// The table it stands on again once the collector looks at it.
pub(crate) fn unrecorded(table: &Table) -> Option<&'static Table> {
    ENTRIES.take_back(table).or_else(|| ARRAYS.take_back(table)).or_else(|| SHARED.take_back(table))
}

/// What an object holds after its header.
pub(crate) trait Body: 'static {
    const VISIT: Option<Visit> = None;
    /// In place of `VISIT`, for a body that starts green.
    const TABLES: Option<&'static Tables> = None;
}

/// An object Rust makes: the header, then what it holds.
#[repr(C)]
struct Object<T> {
    header: Header,
    body: T,
}

impl<T: Body> Object<T> {
    const TABLE: &'static Table = &Table {
        free: Self::free,
        visit: T::VISIT,
        numbered: 0,
        json: None,
        keyed: None,
        value: 0,
        shared: Self::free,
    };

    unsafe extern "C" fn free(object: NonNull<Header>) {
        if T::VISIT.is_some() || T::TABLES.is_some() {
            // SAFETY: the object is not freed yet.
            unsafe { sharp_cycle_forget(object) };
        }
        // SAFETY: the caller's contract, which is this function's.
        unsafe { Self::drop_box(object) };
    }

    unsafe extern "C" fn drop_box(object: NonNull<Header>) {
        // SAFETY: only `Reference::new` gives an object this table, and its last holder is gone.
        drop(unsafe { Box::from_raw(object.cast::<Self>().as_ptr()) });
    }
}

/// The body of the object at `object`, for the collector to visit.
///
/// # Safety
///
/// `object` is a live object whose body is a `T`, and nothing else reads or writes it now.
pub(crate) unsafe fn body_of<'object, T>(object: NonNull<Header>) -> &'object mut T {
    // SAFETY: the caller's contract above.
    unsafe { &mut object.cast::<Object<T>>().as_mut().body }
}

/// The body of an object of one of PHP's built-in classes, which PHP numbers as any object.
struct Numbered<T> {
    number: Number,
    held: T,
}

impl<T> Body for Numbered<T> where T: 'static {}

impl<T> Drop for Numbered<T> {
    fn drop(&mut self) {
        self.number.give();
    }
}

impl Table {
    /// The table of a built-in class whose objects hold a `T`, which no cycle goes through.
    pub(crate) const fn built_in<T>() -> Self
    where
        T: 'static,
    {
        Self {
            free: Object::<Numbered<T>>::free,
            visit: None,
            numbered: 1,
            json: None,
            keyed: None,
            value: 0,
            shared: Object::<Numbered<T>>::free,
        }
    }
}

/// One holder of a counted object.
#[repr(transparent)]
#[derive(Debug)]
pub struct Reference(NonNull<Header>);

impl Reference {
    /// One more holder of `object`.
    ///
    /// # Safety
    ///
    /// `object` is live.
    pub(crate) unsafe fn hold(object: NonNull<Header>) -> Self {
        // SAFETY: the caller's contract above.
        unsafe { object.as_ref() }.count(1);

        Self(object)
    }

    /// The holder of `object` that the caller gives.
    ///
    /// # Safety
    ///
    /// `object` is live, and nothing else takes the holder.
    pub(crate) unsafe fn given(object: NonNull<Header>) -> Self {
        Self(object)
    }

    pub(crate) fn new<T>(body: T) -> Self
    where
        T: Body,
    {
        let table = T::TABLES.map_or(Object::<T>::TABLE, |tables| &tables.green);
        let header = Header { holders: AtomicI64::new(1), table: Cell::new(table) };

        Self(NonNull::from(Box::leak(Box::new(Object { header, body }))).cast())
    }

    /// A new object of the built-in class the table is of.
    pub(crate) fn built_in<T>(table: &'static Table, held: T) -> Self
    where
        T: 'static,
    {
        let header = Header { holders: AtomicI64::new(1), table: Cell::new(table) };
        let object = Object { header, body: Numbered { number: Number::take(), held } };

        Self(NonNull::from(Box::leak(Box::new(object))).cast())
    }

    /// The object's number, or 0 for an object that has none.
    pub(crate) fn number(&self) -> u32 {
        self.numbered().map_or(0, |number| number.handle.get())
    }

    /// Has the object's free tell the maps that hold it as a key, and gives its number.
    ///
    /// # Panics
    ///
    /// Panics for an object with no number, which no map can hold yet.
    pub(crate) fn watch(&self) -> u32 {
        let Some(number) = self.numbered().filter(|number| number.handle.get() != 0) else {
            panic!("a WeakMap holds no key without an object number yet");
        };
        number.flags.set(number.flags.get() | WATCHED);

        number.handle.get()
    }

    /// Has [`Reference::disarm`] find the object, and gives its number, where it has one.
    pub(crate) fn arm(&self) -> Option<u32> {
        let number = self.numbered().filter(|number| number.handle.get() != 0)?;
        number.flags.set(number.flags.get() | ARMED);

        Some(number.handle.get())
    }

    /// The number of the object where [`Reference::arm`] marked it, which it no longer is.
    ///
    /// # Safety
    ///
    /// `object` is live.
    pub(crate) unsafe fn disarm(object: NonNull<Header>) -> Option<u32> {
        let object = std::mem::ManuallyDrop::new(Self(object));
        let number = object.numbered().filter(|number| number.flags.get() & ARMED != 0)?;
        number.flags.set(number.flags.get() & !ARMED);

        Some(number.handle.get())
    }

    /// The reference compiled code holds, which the caller lets go of by no drop.
    ///
    /// # Safety
    ///
    /// `object` is live.
    pub(crate) unsafe fn unheld(object: NonNull<Header>) -> Self {
        Self(object)
    }

    pub(crate) fn object_pointer(&self) -> NonNull<Header> {
        self.0
    }

    /// Lets go of this holder without freeing the object where it was the last, and gives how many are left.
    pub(crate) fn let_go(self) -> i64 {
        let left = self.header().count(-1);
        if left > 0 && self.header().table.get().visit.is_some() {
            // SAFETY: the object is live, and its table can visit what it holds.
            unsafe { sharp_cycle_root(self.0) };
        }
        std::mem::forget(self);

        left
    }

    fn armed(&self) -> bool {
        self.numbered().is_some_and(|number| number.flags.get() & ARMED != 0)
    }

    fn numbered(&self) -> Option<&Number> {
        // SAFETY: an object whose table says it is numbered holds its `Number` after its header.
        (self.header().table.get().numbered == 1).then(|| unsafe { self.body::<Number>() })
    }

    /// What an object `built_in` made with the table holds, or none for any other object.
    pub(crate) fn held_by<T>(&self, table: &'static Table) -> Option<&T>
    where
        T: 'static,
    {
        // SAFETY: only `built_in` gives an object this table, with a `T`, as `Table::built_in` says.
        std::ptr::eq(self.header().table.get(), table).then(|| unsafe { &self.body::<Numbered<T>>().held })
    }

    /// How many hold the object.
    #[must_use]
    pub fn holders(&self) -> i64 {
        self.header().holders()
    }

    /// The text of the object's class value, or none for an object of no class of the program.
    pub(crate) fn class_value(&self) -> Option<Text> {
        let at = self.header().table.get().value;
        // SAFETY: a nonzero address is of the `string` compiled code holds for as long as the program.
        (at != 0).then(|| Text::clone(&*unsafe { std::mem::transmute::<usize, ManuallyDrop<Text>>(at) }))
    }

    /// Where the object is, which compiled code lays out.
    pub(crate) fn object(&self) -> *const c_void {
        self.0.as_ptr().cast()
    }

    fn header(&self) -> &Header {
        // SAFETY: the object lives while it has a holder, as `self` is.
        unsafe { self.0.as_ref() }
    }

    /// Whether the two are one key: one object, or two of one class whose `==` says so.
    fn same_key(&self, other: &Self) -> bool {
        if self.0 == other.0 {
            return true;
        }
        let (Some(one), Some(two)) = (self.header().table.get().keyed, other.header().table.get().keyed) else {
            return false;
        };

        // SAFETY: both live while they have a holder, and the two are of the class whose `==` this is.
        std::ptr::fn_addr_eq(one.equals, two.equals) && unsafe { (one.equals)(self.0, other.0) != 0 }
    }

    /// The object's `hash()`, or its address where its class has no `==`.
    fn key_hash(&self) -> i64 {
        match self.header().table.get().keyed {
            // SAFETY: the object lives while it has a holder, and is of the class whose `hash()` this is.
            Some(keying) => unsafe { (keying.hash)(self.0) },
            None => self.0.as_ptr() as i64,
        }
    }

    /// What `Json.encode` writes for the object.
    pub(crate) fn described(&self) -> Option<&'static Described> {
        self.header().table.get().json
    }

    /// What follows the header.
    ///
    /// # Safety
    ///
    /// The object starts its body with a `T`.
    pub(crate) unsafe fn body<T>(&self) -> &T {
        // SAFETY: the caller's contract above, and the object lives while `self` holds it.
        unsafe { &self.0.cast::<Object<T>>().as_ref().body }
    }

    /// What follows the header, to write: an object with other holders becomes a copy first.
    ///
    /// # Safety
    ///
    /// The object starts its body with a `T`.
    #[inline]
    pub(crate) unsafe fn own<T>(&mut self) -> &mut T
    where
        T: Body + Clone,
    {
        if self.holders() > 1 {
            // SAFETY: the caller's contract above.
            let copy = Self::new(unsafe { self.body::<T>() }.clone());
            let table = self.header().table.get();
            copy.header().table.set(unrecorded(table).unwrap_or(table));
            // A copy that stands where app state stood is app state, so what holds it never holds what is not.
            if self.header().app() {
                copy.header().share();
            }
            // The old holder goes once the copy stands in its place, so the collector reads no freed one.
            drop(std::mem::replace(self, copy));
        }
        // SAFETY: the caller's contract above, and no other holder reads the object.
        unsafe { &mut self.0.cast::<Object<T>>().as_mut().body }
    }

    /// Another holder of the object, until it is written or read.
    pub(crate) fn hold_for_now(&self) -> HeldForNow {
        HeldForNow(ManuallyDrop::new(self.clone()))
    }

    /// Whether the object never held one that can be in a cycle.
    pub(crate) fn is_green(&self, tables: &'static Tables) -> bool {
        std::ptr::eq(self.header().table.get(), &raw const tables.green)
    }

    /// Says that the object holds an array or an object from now on.
    pub(crate) fn colour_as(&self, tables: &'static Tables) {
        if std::ptr::eq(self.header().table.get(), &raw const tables.green) {
            self.header().table.set(&tables.colored);
        }
    }

    /// Whether the object's body is the one the tables are for.
    pub(crate) fn has(&self, tables: &'static Tables) -> bool {
        let table = self.header().table.get();
        let held = [&raw const tables.green, &raw const tables.colored, &raw const tables.buffered];

        held.into_iter().any(|one| std::ptr::eq(table, one))
    }

    /// Whether both are holders of one object.
    pub(crate) fn same(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

/// A second holder of an object for a while. Who else lets go of the object meanwhile tells the collector of it, so
/// this one goes without a word to it.
pub(crate) struct HeldForNow(ManuallyDrop<Reference>);

impl Deref for HeldForNow {
    type Target = Reference;

    fn deref(&self) -> &Reference {
        &self.0
    }
}

impl Drop for HeldForNow {
    fn drop(&mut self) {
        let table = self.0.header().table.get();
        if self.0.header().count(-1) == 0 {
            let free = if parallel::running() { table.shared } else { table.free };
            // SAFETY: the object's own table frees it, and no holder is left to read it.
            unsafe { free(self.0.0) };
        }
    }
}

impl Clone for Reference {
    fn clone(&self) -> Self {
        self.header().count(1);

        Self(self.0)
    }
}

impl Drop for Reference {
    fn drop(&mut self) {
        let table = self.header().table.get();
        if self.header().count(-1) == 0 {
            let free = if parallel::running() { table.shared } else { table.free };
            // SAFETY: the object's own table frees it, and no holder is left to read it.
            unsafe { free(self.0) };
        } else if table.visit.is_some() {
            // SAFETY: the object is live, and its table can visit what it holds.
            unsafe { sharp_cycle_root(self.0) };
        }
    }
}

/// What hashes a `string` key, seeded once for the process.
pub(crate) static TEXT_HASHER: LazyLock<foldhash::fast::RandomState> =
    LazyLock::new(foldhash::fast::RandomState::default);

const UTF8_VALID: u64 = 1 << 55;
const UTF8_INVALID: u64 = 1 << 56;
/// Each byte is a character. It stands beside `UTF8_VALID`.
const ASCII: u64 = 1 << 54;
const UTF8_CHECKED: u64 = UTF8_VALID | UTF8_INVALID;
/// A function that counts the text's characters from its start was called once.
const ASKED: u64 = 1 << 57;
/// A thread has an index of where the text's characters start, as [`crate::wide`] keeps it.
const INDEXED: u64 = 1 << 58;
/// The bits of the word that are no part of the hash.
const CHARS: u64 = UTF8_CHECKED | ASCII | ASKED | INDEXED;
/// What the word says of an ASCII text, which compiled code writes into each literal that is one.
pub const KNOWN_ASCII: u64 = UTF8_VALID | ASCII;

pub trait Chars {
    fn chars_bytes(&self) -> &[u8];

    fn utf8(&self) -> Option<&str> {
        std::str::from_utf8(self.chars_bytes()).ok()
    }

    /// Whether each byte is known to be a character of its own, which only a text that keeps the answer says.
    fn ascii(&self) -> bool {
        false
    }
}

impl Chars for [u8] {
    fn chars_bytes(&self) -> &[u8] {
        self
    }
}

impl<const N: usize> Chars for [u8; N] {
    fn chars_bytes(&self) -> &[u8] {
        self
    }
}

impl Chars for Vec<u8> {
    fn chars_bytes(&self) -> &[u8] {
        self
    }
}

impl Chars for Text {
    fn chars_bytes(&self) -> &[u8] {
        self
    }

    #[inline]
    fn utf8(&self) -> Option<&str> {
        // SAFETY: `chars` checked these bytes, which never change.
        (self.chars() & UTF8_VALID != 0).then(|| unsafe { std::str::from_utf8_unchecked(self) })
    }

    #[inline]
    fn ascii(&self) -> bool {
        self.chars() & ASCII != 0
    }
}

thread_local! {
    /// The text of each byte, once the thread asked for it.
    static EACH_BYTE: [OnceCell<Text>; 256] = const { [const { OnceCell::new() }; 256] };
}

/// A `string`: bytes in a buffer of its own, or a view into another's.
#[repr(transparent)]
#[derive(Clone, Debug)]
pub struct Text(Reference);

/// What a `string` object holds. Compiled code writes a literal as one that no holder ever frees.
#[repr(C)]
struct Bytes {
    start: NonNull<u8>,
    length: usize,
    /// The text whose buffer this one views, or the [`Growing`] buffer it stands in, and none for a text that owns its
    /// buffer.
    of: Option<Reference>,
    /// The hash the bytes have as a key, or 0 until one is asked for, as PHP's `zend_string` keeps it. Three of its bits
    /// say whether the bytes are UTF-8 and ASCII, once that was asked.
    hash: AtomicU64,
}

impl Body for Bytes {}

pub const STRING: Layout = Layout {
    name: "string",
    offsets: &[
        offset_of!(Object<Bytes>, header.holders),
        offset_of!(Object<Bytes>, header.table),
        offset_of!(Object<Bytes>, body.start),
        offset_of!(Object<Bytes>, body.length),
        offset_of!(Object<Bytes>, body.of),
        offset_of!(Object<Bytes>, body.hash),
    ],
    size: Some(size_of::<Object<Bytes>>()),
};

impl Drop for Bytes {
    fn drop(&mut self) {
        self.forget_index();
        if self.of.is_none() {
            let buffer = NonNull::slice_from_raw_parts(self.start, self.length);
            // SAFETY: `Text::new` leaked this box, and each view of it holds this object, so none is left.
            drop(unsafe { Box::from_raw(buffer.as_ptr()) });
        }
    }
}

/// The bytes from which a joined text gets a buffer with room after it.
const GROWS: usize = 256;

/// A buffer with room after the texts that stand in it. A join onto the last of them writes its parts there, so a
/// text that grows by one part after another copies each part once, as PHP's `.=` does.
struct Growing {
    start: NonNull<u8>,
    capacity: usize,
    /// The bytes that texts hold, which never change. Who moves it from the end of a text has the bytes it moves over.
    used: AtomicUsize,
}

impl Body for Growing {}

static GROWING: Table = Table {
    free: Object::<Growing>::free,
    visit: None,
    numbered: 0,
    json: None,
    keyed: None,
    value: 0,
    shared: Object::<Growing>::free,
};

impl Drop for Growing {
    fn drop(&mut self) {
        // SAFETY: `Growing::with_room` took the buffer from a `Vec` of this capacity, and no text stands in it.
        drop(unsafe { Vec::from_raw_parts(self.start.as_ptr(), 0, self.capacity) });
    }
}

impl Growing {
    /// A buffer that `length` bytes are about to fill, with room for half as many more.
    fn with_room(length: usize) -> Reference {
        let mut buffer = ManuallyDrop::new(Vec::with_capacity(length.saturating_add(length / 2)));
        let start = NonNull::new(buffer.as_mut_ptr()).unwrap_or(NonNull::dangling());
        let body = Self { start, capacity: buffer.capacity(), used: AtomicUsize::new(length) };
        let header = Header { holders: AtomicI64::new(1), table: Cell::new(&GROWING) };

        Reference(NonNull::from(Box::leak(Box::new(Object { header, body }))).cast())
    }

    /// Takes the `added` bytes after the first `end`, when `end` is where its last text ends and it has room for them.
    fn take(&self, end: usize, added: usize) -> bool {
        self.capacity - end >= added
            && self.used.compare_exchange(end, end + added, Ordering::AcqRel, Ordering::Relaxed).is_ok()
    }
}

/// Writes the texts one after another from `place` on.
///
/// # Safety
///
/// `place` starts as many bytes as the texts hold, which nothing else reads or writes now.
unsafe fn write_all(mut place: NonNull<u8>, texts: &[Text]) {
    for text in texts {
        // SAFETY: the caller's contract above.
        unsafe { write_at(place, text) };
        // SAFETY: as above.
        place = unsafe { place.add(text.len()) };
    }
}

/// Writes the bytes from `place` on. Up to 32 of them are written as their first and their last ones, whose number is
/// known here, since a call that copies them costs more than the copy.
///
/// # Safety
///
/// `place` starts as many bytes, which nothing else reads or writes now.
#[inline]
unsafe fn write_at(place: NonNull<u8>, bytes: &[u8]) {
    /// Writes `PART` to twice `PART` bytes, or gives false for fewer or more.
    ///
    /// # Safety
    ///
    /// As [`write_at`].
    #[inline(always)]
    unsafe fn ends<const PART: usize>(place: NonNull<u8>, bytes: &[u8]) -> bool {
        let (Some(first), Some(last)) = (bytes.first_chunk::<PART>(), bytes.last_chunk::<PART>()) else {
            return false;
        };
        if bytes.len() > 2 * PART {
            return false;
        }
        // SAFETY: the caller's contract above.
        unsafe { place.cast::<[u8; PART]>().write(*first) };
        // SAFETY: as above.
        let end = unsafe { place.add(bytes.len() - PART) };
        // SAFETY: as above.
        unsafe { end.cast::<[u8; PART]>().write(*last) };

        true
    }

    let length = bytes.len();
    // SAFETY: the caller's contract above, as in each of these.
    let written = length == 0
        || length > 1 && length <= 4 && unsafe { ends::<2>(place, bytes) }
        || length > 4 && length <= 8 && unsafe { ends::<4>(place, bytes) }
        || length > 8 && length <= 16 && unsafe { ends::<8>(place, bytes) }
        || length > 16 && unsafe { ends::<16>(place, bytes) }
        || length == 1 && unsafe { ends::<1>(place, bytes) };
    if !written {
        // SAFETY: the caller's contract above.
        unsafe { place.copy_from_nonoverlapping(NonNull::from(bytes).cast(), bytes.len()) };
    }
}

impl Bytes {
    /// The table of a `string` whose bytes stand after its object, in one allocation.
    const COPIED: &'static Table = &Table {
        free: Self::free_copied,
        visit: None,
        numbered: 0,
        json: None,
        keyed: None,
        value: 0,
        shared: Self::free_copied,
    };

    /// Lets no thread read the index it has of this text, which is about to be freed.
    fn forget_index(&self) {
        if self.hash.load(Ordering::Relaxed) & INDEXED != 0 {
            crate::wide::forget(std::ptr::from_ref(self).addr());
        }
    }

    /// The allocation of an object and `length` bytes after it.
    fn with_bytes(length: usize) -> std::alloc::Layout {
        let size = size_of::<Object<Self>>().saturating_add(length);

        std::alloc::Layout::from_size_align(size, align_of::<Object<Self>>())
            .unwrap_or_else(|_| panic!("a string of {length} bytes is more than memory holds"))
    }

    unsafe extern "C" fn free_copied(object: NonNull<Header>) {
        // SAFETY: only `Text::beside` gives an object this table, and its last holder is gone.
        let bytes = &unsafe { object.cast::<Object<Self>>().as_ref() }.body;
        bytes.forget_index();
        let length = bytes.length;
        // SAFETY: `Text::beside` allocated it so, and nothing in it drops.
        unsafe { std::alloc::dealloc(object.as_ptr().cast(), Self::with_bytes(length)) };
    }
}

impl Text {
    /// A copy of the bytes, held in one allocation with its object, as PHP's `zend_string` is.
    #[must_use]
    pub fn copied(bytes: &[u8]) -> Self {
        // SAFETY: the place holds `bytes.len()` bytes, and nothing else has the new allocation.
        Self::beside(bytes.len(), |place| unsafe { write_at(place, bytes) })
    }

    /// The `float` to 14 significant digits.
    #[must_use]
    pub fn of_float(value: f64) -> Self {
        match short_text(value, &mut [0; 24]) {
            Some(text) => Self::copied(text).known_ascii(),
            None => Self::new(float_text(value, Some(14))),
        }
    }

    /// The `int` in decimal.
    #[must_use]
    pub fn of_int(value: i64) -> Self {
        match u32::try_from(value) {
            Ok(value @ 0..100_000_000) => {
                let (digits, count) = few_digits(value);

                Self::copied(&digits[..count])
            }
            _ => Self::copied(itoa::Buffer::new().format(value).as_bytes()),
        }
        .known_ascii()
    }

    /// A text of the `length` bytes that `fill` writes, each 0 before, in one allocation with its object.
    pub(crate) fn written(length: usize, fill: impl FnOnce(&mut [u8])) -> Self {
        Self::beside(length, |place| {
            // SAFETY: the place holds `length` bytes, and nothing else has the new allocation.
            unsafe { place.write_bytes(0, length) };
            // SAFETY: as above, and each byte is written.
            fill(unsafe { NonNull::slice_from_raw_parts(place, length).as_mut() });
        })
    }

    /// A text of the `length` bytes that `fill` writes from the place it gets, in one allocation with its object.
    fn beside(length: usize, fill: impl FnOnce(NonNull<u8>)) -> Self {
        let layout = Bytes::with_bytes(length);
        // SAFETY: the layout holds the object at least.
        let memory = unsafe { std::alloc::alloc(layout) };
        // The layout is of the object's alignment.
        #[allow(clippy::cast_ptr_alignment)]
        let object = memory.cast::<Object<Bytes>>();
        let Some(object) = NonNull::new(object) else {
            std::alloc::handle_alloc_error(layout);
        };
        // SAFETY: the allocation holds the object and then `length` bytes.
        let start = unsafe { object.add(1) }.cast::<u8>();
        fill(start);
        let header = Header { holders: AtomicI64::new(1), table: Cell::new(Bytes::COPIED) };
        let body = Bytes { start, length, of: None, hash: AtomicU64::new(0) };
        // SAFETY: as above.
        unsafe { object.write(Object { header, body }) };

        Self(Reference(object.cast()))
    }

    /// The texts one after another.
    fn joined(parts: &[Self]) -> Self {
        let length = parts.iter().map(|part| part.len()).sum();
        // What each part is known to be, all of them together are.
        let known = parts.iter().fold(KNOWN_ASCII, |known, part| known & part.bytes().hash.load(Ordering::Relaxed));
        let Some((first, rest)) = parts.split_first().filter(|(first, _)| {
            // Where the first part is the smaller one, a copy of it costs no more than the others do.
            first.len() >= GROWS && length - first.len() <= first.len()
        }) else {
            // SAFETY: the place holds the bytes of all parts, and nothing else has it yet.
            return Self::beside(length, |place| unsafe { write_all(place, parts) }).known(known);
        };
        let added = length - first.len();
        if added == 0 {
            return first.clone();
        }
        let held = first.bytes();
        if let Some(buffer) = held.of.as_ref().filter(|of| std::ptr::eq(of.header().table.get(), &raw const GROWING)) {
            // SAFETY: only a `Growing` has this table.
            let growing = unsafe { buffer.body::<Growing>() };
            // SAFETY: a text of this buffer starts inside it.
            let end = unsafe { held.start.offset_from_unsigned(growing.start) } + held.length;
            if growing.take(end, added) {
                // SAFETY: the buffer has `added` bytes after the first `end`.
                let place = unsafe { growing.start.add(end) };
                // SAFETY: `take` gave these bytes to this call alone.
                unsafe { write_all(place, rest) };

                return Self::within(held.start, length, buffer.clone()).known(known);
            }
        }
        let buffer = Growing::with_room(length);
        // SAFETY: the buffer is new, and holds a `Growing`.
        let start = unsafe { buffer.body::<Growing>() }.start;
        // SAFETY: it has room for all parts, and nothing else has it yet.
        unsafe { write_all(start, parts) };

        Self::within(start, length, buffer).known(known)
    }

    /// The text, which was just made, once it says what its bytes are known to be: some of [`KNOWN_ASCII`], or nothing.
    fn known(self, known: u64) -> Self {
        // No other holder reads it yet, and no hash was asked for.
        self.bytes().hash.store(known, Ordering::Relaxed);

        self
    }

    /// The text, which was just made and holds ASCII bytes alone.
    pub(crate) fn known_ascii(self) -> Self {
        self.known(KNOWN_ASCII)
    }

    /// A text made of the characters of `of`, which is UTF-8 where that is.
    pub(crate) fn of_changed(of: &Self, changed: Vec<u8>) -> Self {
        let known = of.utf8().is_some() && !changed.is_ascii();
        let text = Self::new(changed);

        if known { text.known(UTF8_VALID) } else { text }
    }

    /// A string of a JSON document, which is UTF-8, and with `ascii` is ASCII.
    pub(crate) fn of_json(bytes: &[u8], ascii: bool) -> Self {
        match *bytes {
            [byte] => Self::of_byte(byte),
            _ => Self::copied(bytes).known(if ascii { KNOWN_ASCII } else { UTF8_VALID }),
        }
    }

    /// A text of its own of a part of this one, which is ASCII where this one is known to be.
    #[must_use]
    pub fn part(&self, part: &[u8]) -> Self {
        let taken = Self::of_part(part);
        // The texts of one byte are shared, and each keeps what it is.
        if part.len() != 1 && self.bytes().hash.load(Ordering::Relaxed) & ASCII != 0 {
            return taken.known_ascii();
        }

        taken
    }

    /// The text of the `length` bytes at `start`, which `of` keeps.
    fn within(start: NonNull<u8>, length: usize, of: Reference) -> Self {
        Self(Reference::new(Bytes { start, length, of: Some(of), hash: AtomicU64::new(0) }))
    }

    /// The text of the one byte, which each thread makes once and then shares, as PHP interns its `ZSTR_CHAR`.
    pub(crate) fn of_byte(byte: u8) -> Self {
        // A thread that ends lets go of its values after its table is gone.
        EACH_BYTE.try_with(|made| Self::made(made, byte)).unwrap_or_else(|_| Self::copied(&[byte]))
    }

    fn made(made: &[OnceCell<Self>; 256], byte: u8) -> Self {
        made[usize::from(byte)].get_or_init(|| Self::copied(&[byte])).clone()
    }

    #[must_use]
    pub fn new(bytes: Vec<u8>) -> Self {
        // One allocation for a short text, which costs less to free than the copy costs.
        if bytes.len() < GROWS {
            return Self::copied(&bytes);
        }
        let buffer = Box::leak(bytes.into_boxed_slice());
        let length = buffer.len();

        Self(Reference::new(Bytes { start: NonNull::from(buffer).cast(), length, of: None, hash: AtomicU64::new(0) }))
    }

    /// What `wrap` makes of [`Text::of_byte`] of each byte.
    pub(crate) fn of_each_byte<T>(bytes: impl Iterator<Item = u8>, wrap: impl Fn(Self) -> T) -> Vec<T> {
        // The thread's table is found once for them all.
        EACH_BYTE.with(|made| bytes.map(|byte| wrap(Self::made(made, byte))).collect())
    }

    /// The bytes of `range`, which share this text's buffer.
    ///
    /// # Panics
    ///
    /// When `range` is not inside the text.
    #[must_use]
    pub fn view(&self, range: Range<usize>) -> Self {
        let part = &self[range];
        let of = self.bytes().of.clone().unwrap_or_else(|| self.0.clone());

        Self::within(NonNull::from(part).cast(), part.len(), of)
    }

    /// The hash of the bytes as a key, worked out once for each text.
    #[inline]
    pub(crate) fn key_hash(&self) -> u64 {
        let kept = &self.bytes().hash;
        let hash = kept.load(Ordering::Relaxed) & !CHARS;
        if hash != 0 {
            return hash;
        }
        let hash = TEXT_HASHER.hash_one(&**self) & !CHARS;
        self.keep(hash);

        hash
    }

    /// Which of [`CHARS`] the bytes have, worked out once for each text.
    #[inline]
    fn chars(&self) -> u64 {
        let kept = &self.bytes().hash;
        let known = kept.load(Ordering::Relaxed) & (UTF8_CHECKED | ASCII);
        if known != 0 {
            return known;
        }
        let found = if is_ascii(self) {
            KNOWN_ASCII
        } else if std::str::from_utf8(self).is_ok() {
            UTF8_VALID
        } else {
            UTF8_INVALID
        };
        self.keep(found);

        found
    }

    /// Adds the bits to the word that keeps the hash and what the bytes are.
    fn keep(&self, bits: u64) {
        let kept = &self.bytes().hash;
        if SHARP_ALONE.load(Ordering::Relaxed) {
            kept.store(kept.load(Ordering::Relaxed) | bits, Ordering::Relaxed);
        } else {
            kept.fetch_or(bits, Ordering::Relaxed);
        }
    }

    /// Where the text's object is, which no other text that lives has.
    pub(crate) fn place(&self) -> usize {
        std::ptr::from_ref(self.bytes()).addr()
    }

    /// Whether this was called before.
    pub(crate) fn asked(&self) -> bool {
        let asked = self.bytes().hash.load(Ordering::Relaxed) & ASKED != 0;
        if !asked {
            self.keep(ASKED);
        }

        asked
    }

    /// Says that a thread has an index of the text.
    pub(crate) fn index(&self) {
        self.keep(INDEXED);
    }

    /// A text of its own of a part of another.
    #[must_use]
    pub fn of_part(part: &[u8]) -> Self {
        match *part {
            [byte] => Self::of_byte(byte),
            _ => Self::copied(part),
        }
    }

    /// How many hold the text.
    #[must_use]
    pub fn holders(&self) -> i64 {
        self.0.holders()
    }

    fn bytes(&self) -> &Bytes {
        // SAFETY: a `Text` refers to an object whose body is `Bytes`.
        unsafe { self.0.body() }
    }
}

impl Deref for Text {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        let bytes = self.bytes();
        // SAFETY: `start` points at `length` bytes of the buffer the object, or the one it views, keeps unchanged.
        unsafe { std::slice::from_raw_parts(bytes.start.as_ptr(), bytes.length) }
    }
}

/// The `string` that holds each of `count` texts at `parts` one after another.
///
/// # Safety
///
/// `parts` points at `count` texts, which stay unchanged during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_text_join(parts: *const Text, count: usize) -> Text {
    // SAFETY: the caller's contract above.
    Text::joined(unsafe { std::slice::from_raw_parts(parts, count) })
}

/// `value` in decimal.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_int(value: i64) -> Text {
    Text::of_int(value)
}

/// Whether two `string?`s are both null or hold the same bytes. The caller stays the holder of each.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_equals(left: ManuallyDrop<Option<Text>>, right: ManuallyDrop<Option<Text>>) -> bool {
    match (left.as_deref(), right.as_deref()) {
        (Some(left), Some(right)) => alike(left, right),
        (left, right) => left.is_none() && right.is_none(),
    }
}

/// Whether both are the same bytes. Most texts a program compares are short, and two reads of each tell those apart.
#[inline]
pub(crate) fn alike(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    if let (Some(first), Some(last), Some(other), Some(other_last)) =
        (left.first_chunk::<8>(), left.last_chunk::<8>(), right.first_chunk::<8>(), right.last_chunk::<8>())
    {
        return first == other && last == other_last && (left.len() <= 16 || left == right);
    }
    if let (Some(first), Some(last), Some(other), Some(other_last)) =
        (left.first_chunk::<4>(), left.last_chunk::<4>(), right.first_chunk::<4>(), right.last_chunk::<4>())
    {
        return first == other && last == other_last;
    }

    left.iter().zip(right).all(|(byte, other)| byte == other)
}

/// The number whose order is the order of the bytes.
#[allow(clippy::big_endian_bytes, reason = "the first byte weighs the most")]
pub(crate) fn bytes_rank(bytes: [u8; 8]) -> u64 {
    u64::from_be_bytes(bytes)
}

/// The bytes whose [`bytes_rank`] is `rank`.
#[allow(clippy::big_endian_bytes, reason = "the first byte weighs the most")]
pub(crate) fn rank_bytes(rank: u64) -> [u8; 8] {
    rank.to_be_bytes()
}

/// Whether each byte is ASCII. A short text is read as two numbers that overlap.
#[inline]
fn is_ascii(text: &[u8]) -> bool {
    if text.len() <= 16
        && let (Some(first), Some(last)) = (text.first_chunk::<8>(), text.last_chunk::<8>())
    {
        return first.iter().chain(last).fold(0, |bits, byte| bits | byte) < 0x80;
    }

    text.is_ascii()
}

/// The order of two `string`s by their bytes: -1, 0 or 1. The caller stays the holder of each.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_compare(left: ManuallyDrop<Text>, right: ManuallyDrop<Text>) -> i64 {
    let (left, right): (&[u8], &[u8]) = (&left, &right);
    // Most texts differ in the first bytes, which one number holds of each.
    if let (Some(first), Some(other)) = (left.first_chunk(), right.first_chunk()) {
        let order = bytes_rank(*first).cmp(&bytes_rank(*other));
        if order.is_ne() {
            return order as i64;
        }
    }

    left.cmp(right) as i64
}

/// The parts of a `Vec` at fixed places, which compiled code reads the elements and the length from: what a `List`
/// object holds, the values of an array that is a list, and the entries of a table.
#[derive(Debug)]
#[repr(C)]
pub(crate) struct Elements<T> {
    start: NonNull<T>,
    length: usize,
    capacity: usize,
    /// The places of the room before `start`, which elements taken off the front left, or that wait for more there.
    before: usize,
}

pub const LIST: Layout = Layout {
    name: "List",
    offsets: &[
        offset_of!(Object<Elements<u64>>, header.holders),
        offset_of!(Object<Elements<u64>>, header.table),
        offset_of!(Object<Elements<u64>>, body.start),
        offset_of!(Object<Elements<u64>>, body.length),
        offset_of!(Object<Elements<u64>>, body.capacity),
    ],
    size: None,
};

impl<T> Elements<T> {
    pub(crate) fn new(elements: Vec<T>) -> Self {
        let mut elements = ManuallyDrop::new(elements);
        // SAFETY: a `Vec`'s pointer is never null.
        let start = unsafe { NonNull::new_unchecked(elements.as_mut_ptr()) };

        Self { start, length: elements.len(), capacity: elements.capacity(), before: 0 }
    }

    /// The elements there is room for.
    pub(crate) fn capacity(&self) -> usize {
        self.capacity
    }

    /// Changes the elements as a `Vec`'s.
    pub(crate) fn change<R>(&mut self, change: impl FnOnce(&mut Vec<T>) -> R) -> R {
        self.move_to_front();
        // SAFETY: the parts are a `Vec`'s, which go back into `self` once it has changed. `change` unwinds only out of a
        // process that ends, as no runtime function returns from a panic.
        let mut held = unsafe { Vec::from_raw_parts(self.start.as_ptr(), self.length, self.capacity) };
        let given = change(&mut held);
        std::mem::forget(std::mem::replace(self, Self::new(held)));

        given
    }

    /// Adds `element` at the end.
    #[inline]
    pub(crate) fn push(&mut self, element: T) {
        if self.length == self.capacity {
            self.grow();
        }
        // SAFETY: there is room for one more past the `length` elements.
        let end = unsafe { self.start.add(self.length) };
        // SAFETY: the place is in the room, and holds no element.
        unsafe { end.write(element) };
        self.length += 1;
    }

    /// Makes room for more elements, out of the way of the writes that have it.
    #[cold]
    #[inline(never)]
    fn grow(&mut self) {
        // Once the room before the elements is as long as they are, it takes them. Where it is shorter they get room for
        // half as many more, so a list that grows at its end and loses its first elements moves each a few times only.
        let more = if self.before == 0 { 1 } else { (self.length / 2).max(1) };
        self.change(|held| held.reserve(more));
    }

    /// Moves the elements to the start of their room, as a `Vec` keeps them.
    #[inline]
    fn move_to_front(&mut self) {
        if self.before == 0 {
            return;
        }
        // SAFETY: `before` places stand before `start`.
        let first = unsafe { self.start.sub(self.before) };
        // SAFETY: the room holds the elements at both places.
        unsafe { first.copy_from(self.start, self.length) };
        self.start = first;
        self.capacity += std::mem::take(&mut self.before);
    }

    /// Takes the element at `index` out, and moves the fewer ones of those before and after it.
    ///
    /// # Panics
    ///
    /// When there is no element at `index`.
    pub(crate) fn remove(&mut self, index: usize) -> T {
        assert!(index < self.length, "no element is at the index");
        let after = self.length - index - 1;
        // SAFETY: the index is one of an element.
        let place = unsafe { self.start.add(index) };
        // SAFETY: as above, and the element's place is written over or left out below.
        let taken = unsafe { place.read() };
        self.length -= 1;
        if index < after {
            // SAFETY: the room is at least one element long.
            let second = unsafe { self.start.add(1) };
            // SAFETY: each element before the index moves one place on, over the one that was taken.
            unsafe { second.copy_from(self.start, index) };
            self.start = second;
            self.before += 1;
            self.capacity -= 1;
        } else {
            // SAFETY: as above.
            let next = unsafe { place.add(1) };
            // SAFETY: each element after the index moves one place back, over the one that was taken.
            unsafe { place.copy_from(next, after) };
        }

        taken
    }

    /// Puts `element` at `index`, and moves the fewer ones of those before and after it.
    ///
    /// # Panics
    ///
    /// When `index` is past the end.
    pub(crate) fn insert(&mut self, index: usize, element: T) {
        assert!(index <= self.length, "the index is past the end");
        if index < self.length - index {
            if self.before == 0 {
                self.open_front();
            }
            // SAFETY: a place stands before `start`.
            let first = unsafe { self.start.sub(1) };
            // SAFETY: each element before the index moves one place back, into that place.
            unsafe { first.copy_from(self.start, index) };
            self.start = first;
            self.before -= 1;
            self.capacity += 1;
        } else {
            if self.length == self.capacity {
                self.grow();
            }
            // SAFETY: the index is one of an element or just past the last.
            let place = unsafe { self.start.add(index) };
            // SAFETY: there is room for one more past the elements.
            let next = unsafe { place.add(1) };
            // SAFETY: each element from the index on moves one place on.
            unsafe { next.copy_from(place, self.length - index) };
        }
        // SAFETY: the index is one of the room.
        let place = unsafe { self.start.add(index) };
        // SAFETY: what stood at the place has moved.
        unsafe { place.write(element) };
        self.length += 1;
    }

    /// Moves the elements into room that has places before them too, half as many as they are.
    #[cold]
    #[inline(never)]
    fn open_front(&mut self) {
        let before = self.length / 2 + 4;
        let mut room = ManuallyDrop::new(Vec::<T>::with_capacity(before + self.capacity));
        // SAFETY: a `Vec`'s pointer is never null.
        let first = unsafe { NonNull::new_unchecked(room.as_mut_ptr()) };
        // SAFETY: the room has more than `before` places.
        let start = unsafe { first.add(before) };
        // SAFETY: the new room holds all elements after its first `before` places, and overlaps none of the old one.
        unsafe { start.copy_from_nonoverlapping(self.start, self.length) };
        let old =
            std::mem::replace(self, Self { start, length: self.length, capacity: room.capacity() - before, before });
        let old = ManuallyDrop::new(old);
        // SAFETY: the elements moved out of the old room, whose parts these are.
        drop(unsafe { old.room() });
    }

    /// The `Vec` of the whole room, which holds no element.
    ///
    /// # Safety
    ///
    /// `self` is not used after it.
    unsafe fn room(&self) -> Vec<T> {
        // SAFETY: the room starts `before` places before `start`.
        let first = unsafe { self.start.sub(self.before) };
        // SAFETY: the room came from a `Vec`.
        unsafe { Vec::from_raw_parts(first.as_ptr(), 0, self.before + self.capacity) }
    }

    /// Adds a clone of each of `more` at the end.
    #[inline]
    pub(crate) fn extend(&mut self, more: &[T])
    where
        T: Clone,
    {
        if self.before == 0 {
            self.change(|held| held.extend_from_slice(more));
        } else {
            self.extend_past_gap(more);
        }
    }

    /// [`Elements::extend`] of elements that have places before them.
    #[cold]
    #[inline(never)]
    fn extend_past_gap(&mut self, more: &[T])
    where
        T: Clone,
    {
        if self.capacity - self.length < more.len() {
            // As in `grow`.
            let room = more.len().max(self.length / 2);
            self.change(|held| held.reserve(room));
        }
        for element in more {
            self.push(element.clone());
        }
    }

    /// Forgets every element, so a drop frees their room with no step an element. The caller knows none has one to drop.
    pub(crate) fn forget(&mut self) {
        self.length = 0;
    }
}

impl<T> Deref for Elements<T> {
    type Target = [T];

    #[inline]
    fn deref(&self) -> &[T] {
        // SAFETY: `start` points at `length` elements.
        unsafe { std::slice::from_raw_parts(self.start.as_ptr(), self.length) }
    }
}

impl<T> DerefMut for Elements<T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut [T] {
        // SAFETY: as above, and `self` is held alone.
        unsafe { std::slice::from_raw_parts_mut(self.start.as_ptr(), self.length) }
    }
}

impl<T: Clone> Clone for Elements<T> {
    fn clone(&self) -> Self {
        Self::new(self.to_vec())
    }
}

impl<T: 'static> Body for Elements<T> {
    const VISIT: Option<Visit> = Some(visit_elements::<T>);
}

/// Visits each element of a list of counted objects. A list of anything else holds no object.
unsafe extern "C" fn visit_elements<T>(object: NonNull<Header>, each: Each, context: *mut c_void)
where
    T: 'static,
{
    let any = TypeId::of::<T>() == TypeId::of::<Held>();
    if !any && TypeId::of::<T>() != TypeId::of::<Reference>() {
        return;
    }
    // SAFETY: only a list of `T` has this visit in its table.
    let elements = unsafe { &object.cast::<Object<Elements<T>>>().as_ref().body };
    let start = elements.start.as_ptr().cast::<*mut Header>();
    let words = if any { 2 } else { 1 };
    for index in 0..elements.length {
        // SAFETY: a `Reference` is one pointer, a `Held` two words, and the list holds `length` of them.
        let slot = unsafe { start.add(index * words) };
        // Past the tag of a `string`, the first word of a value of any type is a counted object.
        // SAFETY: as above.
        let tag = unsafe { slot.add(1) }.cast::<u64>();
        // SAFETY: the tag is the second word of the value.
        if any && unsafe { tag.read() } <= COUNTED_TAG {
            continue;
        }
        // SAFETY: the slot is one of the list's own.
        unsafe { each(slot, context) };
    }
}

impl<T> Drop for Elements<T> {
    fn drop(&mut self) {
        // SAFETY: the object is gone after this.
        let _room = unsafe { self.room() };
        // SAFETY: each element is dropped once, before the room is.
        unsafe { NonNull::slice_from_raw_parts(self.start, self.length).drop_in_place() };
    }
}

/// A `List<T>`. A function takes it for the one `T` the compiler knows, so no element is tested while it runs.
#[repr(transparent)]
#[derive(Debug)]
pub struct List<T>(Reference, PhantomData<T>);

impl<T: 'static> List<T> {
    #[must_use]
    pub fn new(elements: Vec<T>) -> Self {
        Self(Reference::new(Elements::new(elements)), PhantomData)
    }

    /// How many hold the list.
    #[must_use]
    pub fn holders(&self) -> i64 {
        self.0.holders()
    }

    /// Replaces the element at `index`, in a copy when the list has other holders.
    ///
    /// # Panics
    ///
    /// When the list has no element at `index`.
    pub fn set(&mut self, index: usize, element: T)
    where
        T: Clone,
    {
        self.own()[index] = element;
    }

    /// What the object holds, once no other holder reads it: a list with other holders becomes a copy first.
    #[inline]
    fn own(&mut self) -> &mut Elements<T>
    where
        T: Clone,
    {
        if self.holders() > 1 {
            let copy = Self::new(self.to_vec());
            // As `Reference::own`.
            if self.0.header().app() {
                copy.0.header().share();
            }
            drop(std::mem::replace(self, copy));
        }
        // SAFETY: a `List<T>` refers to an object whose body is `Elements<T>`, which no other holder reads.
        unsafe { &mut self.0.0.cast::<Object<Elements<T>>>().as_mut().body }
    }

    /// Writes `element` at `index`, and gives the one that stood there.
    ///
    /// # Panics
    ///
    /// When the list has no element at `index`.
    pub fn replace(&mut self, index: usize, element: T) -> T
    where
        T: Clone,
    {
        std::mem::replace(&mut self.own()[index], element)
    }

    /// Takes the element at `index` out of the list.
    ///
    /// # Panics
    ///
    /// When the list has no element at `index`.
    pub fn remove(&mut self, index: usize) -> T
    where
        T: Clone,
    {
        self.own().remove(index)
    }

    /// Puts `element` at `index`.
    ///
    /// # Panics
    ///
    /// When `index` is past the end.
    pub fn insert(&mut self, index: usize, element: T)
    where
        T: Clone,
    {
        self.own().insert(index, element);
    }

    /// Adds a clone of each of `more` at the end.
    pub fn extend(&mut self, more: &[T])
    where
        T: Clone,
    {
        self.own().extend(more);
    }

    /// Adds `element` at the end. A list with other holders becomes a copy first, which they don't see change.
    pub fn add(&mut self, element: T)
    where
        T: Clone,
    {
        self.own().push(element);
    }

    /// The elements of the list and then those of `other`: the list itself, where nothing else holds it.
    fn joined(mut self, other: Self) -> Self
    where
        T: Clone,
    {
        // What app state holds stays as it is.
        if self.holders() > 1 || self.0.header().app() {
            return Self::new([&*self, &*other].concat());
        }
        self.extend(&other);

        self
    }

    /// Changes the elements as a `Vec`'s. A list with other holders becomes a copy first, which they don't see change.
    pub fn change<R>(&mut self, change: impl FnOnce(&mut Vec<T>) -> R) -> R
    where
        T: Clone,
    {
        self.own().change(change)
    }
}

impl<T> Clone for List<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone(), PhantomData)
    }
}

impl<T: 'static> Deref for List<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        // SAFETY: a `List<T>` refers to an object whose body is `Elements<T>`, whose elements change only while one holder
        // writes them.
        let elements: &Elements<T> = unsafe { self.0.body() };

        elements
    }
}

/// The `List` of the `count` values at `values`, each an `int` or the bits of a `float`.
///
/// # Safety
///
/// `values` points at `count` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_list_words(values: *const i64, count: usize) -> List<i64> {
    // SAFETY: the caller's contract above.
    List::new(unsafe { std::slice::from_raw_parts(values, count) }.to_vec())
}

/// The `List<bool>` of the `count` values at `values`.
///
/// # Safety
///
/// `values` points at `count` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_list_bytes(values: *const bool, count: usize) -> List<bool> {
    // SAFETY: the caller's contract above.
    List::new(unsafe { std::slice::from_raw_parts(values, count) }.to_vec())
}

/// The `List` of the `count` objects at `values`, whose holder it becomes.
///
/// # Safety
///
/// `values` points at `count` references, which the caller gives up.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_list_references(values: *const Reference, count: usize) -> List<Reference> {
    // SAFETY: the caller's contract above.
    let values = unsafe { std::slice::from_raw_parts(values.cast::<ManuallyDrop<Reference>>(), count) };
    // SAFETY: the caller gives each reference up, so the list alone drops it.
    List::new(values.iter().map(|value| ManuallyDrop::into_inner(unsafe { std::ptr::read(value) })).collect())
}

/// A value of any type as a `List` holds it: its two words, and a holder of the object they name.
#[repr(transparent)]
#[derive(Debug)]
pub struct Held(Slot);

impl Held {
    /// The value in the slot, which it takes a holder of.
    fn taking(value: Slot) -> Self {
        if counts(false, true, value) {
            retain(value);
        }

        Self(value)
    }

    /// The two words.
    #[must_use]
    pub fn slot(&self) -> &Slot {
        &self.0
    }
}

impl Clone for Held {
    fn clone(&self) -> Self {
        Self::taking(self.0)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        give_up(self.0);
    }
}

/// The `List` of the `count` values of any type at `values`, whose holder it becomes.
///
/// # Safety
///
/// `values` points at `count` values, which the caller gives up.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_list_mixed(values: *const Slot, count: usize) -> List<Held> {
    // SAFETY: the caller's contract above.
    let values = unsafe { std::slice::from_raw_parts(values, count) };

    List::new(values.iter().map(|&value| Held(value)).collect())
}

/// The `List` of the values of `left`, then of `right`, which holds each one too.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_join_mixed(left: List<Held>, right: List<Held>) -> List<Held> {
    left.joined(right)
}

/// Takes every value out of the list the slot holds.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_clear_mixed(list: &mut List<Held>) {
    list.change(Vec::clear);
}

/// Adds a value of any type to the list the slot holds, which becomes its holder.
///
/// # Safety
///
/// `value` points at a value the caller gives up.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_list_add_mixed(list: &mut List<Held>, value: *const Slot) {
    // SAFETY: the caller's contract above.
    list.add(Held(unsafe { value.read() }));
}

/// Replaces a value at an index the list the slot holds has, which becomes the holder of the new one.
///
/// # Safety
///
/// `value` points at a value the caller gives up.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_list_set_mixed(list: &mut List<Held>, index: usize, value: *const Slot) {
    // SAFETY: the caller's contract above.
    list.set(index, Held(unsafe { value.read() }));
}

/// Adds each value of `more` to the list the slot holds, which holds each one too.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_extend_mixed(list: &mut List<Held>, more: ManuallyDrop<List<Held>>) {
    list.extend(&more);
}

/// A run of the values of a `List` of values of any type, in a new `List`. The compiled code checks the range.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_slice_mixed(values: ManuallyDrop<List<Held>>, start: usize, length: usize) -> List<Held> {
    List::new(values[start..start + length].to_vec())
}

/// Takes the value at an index the list the slot holds has out of it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_remove_at_mixed(list: &mut List<Held>, index: usize) -> bool {
    drop(list.remove(index));

    true
}

/// Puts a null at an index the list the slot holds has, or just past its last.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_insert_null_mixed(list: &mut List<Held>, index: usize) -> bool {
    list.insert(index, Held([0, 0]));

    true
}

/// The index of the first value of `list` identical to the one `value` holds, or -1.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_index_of_mixed(list: ManuallyDrop<List<Held>>, value: ManuallyDrop<List<Held>>) -> i64 {
    // SAFETY: compiled code gives two `List`s of values of any type.
    let read = |list: &ManuallyDrop<List<Held>>| unsafe { boxed(std::ptr::from_ref(list).cast(), b"La") };
    let (Mixed::Array(values), Mixed::Array(wanted)) = (read(&list), read(&value)) else {
        return -1;
    };
    let Some((_, wanted)) = wanted.iter().next() else {
        return -1;
    };
    let found = values.iter().position(|(_, held)| held.identical(&wanted));

    found.and_then(|index| i64::try_from(index).ok()).unwrap_or(-1)
}

/// The `List` of the `int`s, or the bits of the `float`s, of `left`, then of `right`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_join_words(left: List<i64>, right: List<i64>) -> List<i64> {
    left.joined(right)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_join_bytes(left: List<bool>, right: List<bool>) -> List<bool> {
    left.joined(right)
}

/// The `List` of the objects of `left`, then of `right`, which holds each one too.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_join_references(left: List<Reference>, right: List<Reference>) -> List<Reference> {
    left.joined(right)
}

/// Adds an `int`, or the bits of a `float`, to the list the slot holds.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_add_word(list: &mut List<i64>, value: i64) {
    list.add(value);
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_add_byte(list: &mut List<bool>, value: bool) {
    list.add(value);
}

/// Adds an object to the list the slot holds, which becomes its holder.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_add_reference(list: &mut List<Reference>, value: Reference) {
    list.add(value);
}

/// Replaces the `int`, or the bits of a `float`, at an index the list the slot holds has.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_set_word(list: &mut List<i64>, index: usize, value: i64) {
    list.set(index, value);
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_set_byte(list: &mut List<bool>, index: usize, value: bool) {
    list.set(index, value);
}

/// Replaces an object at an index the list the slot holds has, which becomes the holder of the new one.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_set_reference(list: &mut List<Reference>, index: usize, value: Reference) {
    list.set(index, value);
}

/// How two objects of a class with `==` are compared as keys: the class's `==` and `hash()`, spec section 19, as
/// functions the runtime calls.
pub struct Keying {
    pub equals: unsafe extern "C" fn(NonNull<Header>, NonNull<Header>) -> u8,
    pub hash: unsafe extern "C" fn(NonNull<Header>) -> i64,
}

/// Whether the two objects are equal as values of an interface: one object, or two of one class whose `==` says so.
/// The `==` leaves what it throws for the code that asked.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_object_equals(one: ManuallyDrop<Reference>, two: ManuallyDrop<Reference>) -> bool {
    one.same_key(&two)
}

/// What a reader of PHP arrays does with a key that is an object: only a `Map` or a `Set` of a PHP# program holds one,
/// and the checker gives none of those readers one.
#[cold]
pub(crate) fn no_object_key() -> ! {
    unreachable!("a key that is an object is held by a `Map` or a `Set` of the program alone")
}

/// A key of a `Map`, or an element of a `Set`: a `string` by its bytes, an object of a class with `==` by that and its
/// `hash()`, and any other by its one word.
#[derive(Debug, Clone)]
pub enum Key {
    Word(i64),
    Text(Text),
    Object(Reference),
}

impl PartialEq for Key {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Key::Word(left), Key::Word(right)) => left == right,
            (Key::Text(left), Key::Text(right)) => left.0.0 == right.0.0 || alike(left, right),
            (Key::Object(left), Key::Object(right)) => left.same_key(right),
            _ => false,
        }
    }
}

impl Eq for Key {}

impl std::hash::Hash for Key {
    fn hash<H>(&self, state: &mut H)
    where
        H: std::hash::Hasher,
    {
        match self {
            Key::Word(word) => word.hash(state),
            Key::Text(text) => (**text).hash(state),
            Key::Object(object) => object.key_hash().hash(state),
        }
    }
}

/// The bytes compiled code writes a value of a `Map` in: the value, then whether a `T?` of a value that is not counted
/// is there.
pub type Slot = [u64; 2];

pub const SLOT: Layout = Layout { name: "Map value's slot", offsets: &[], size: Some(size_of::<Slot>()) };

/// A value of any type, as compiled code holds it and `Held` does: its two words.
pub const ANY: Layout = Layout { name: "Any", offsets: &[0, size_of::<u64>()], size: Some(size_of::<Held>()) };

/// One entry of a `Map`, a `Set` or an array that is no list: zend_hash.c's `Bucket`, 32 bytes as PHP's. Compiled code
/// reads it where it lies, so its places are fixed.
#[derive(Debug)]
#[repr(C)]
pub(crate) struct Entry {
    /// The value's slot, which a `Set` leaves unused.
    value: Slot,
    /// An int key itself, or the object of a `string` key.
    word: u64,
    /// 0 for an int key. A `string` key's is the low 31 bits of its hash, under [`TEXT_KEY`].
    mark: u32,
    /// The entry after this one in its chain, [`END`], or [`GONE`] for one that was removed.
    next: u32,
}

const _: () = assert!(size_of::<Entry>() == 32, "an entry is as large as PHP's");

/// The bit of an entry's mark that says its key is a `string`.
const TEXT_KEY: u32 = 1 << 31;

/// The bit of an entry's mark that says its key is an object compared by its class's `==`, set where [`TEXT_KEY`] is
/// not.
const OBJECT_KEY: u32 = 1 << 30;

/// The `next` of an entry that was removed, whose place stays until the table makes room again.
const GONE: u32 = u32::MAX - 1;

/// The key of an entry, read where it lies: the entry stays its holder, so it is never dropped. A clone of the key it
/// gives is another holder.
pub struct KeyRef<'entry>(ManuallyDrop<Key>, PhantomData<&'entry Entry>);

impl Deref for KeyRef<'_> {
    type Target = Key;

    #[inline]
    fn deref(&self) -> &Key {
        &self.0
    }
}

impl PartialEq for KeyRef<'_> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        *self.0 == *other.0
    }
}

impl KeyRef<'_> {
    /// The key as it is held, which the reader never drops.
    #[inline]
    pub(crate) fn held(self) -> ManuallyDrop<Key> {
        self.0
    }
}

impl Entry {
    /// The entry of the key, whose hash is `hash`, and the value, whose holder it becomes.
    #[inline]
    fn new(hash: u64, key: Key, value: Slot, next: u32) -> Self {
        let (word, mark) = match key {
            Key::Word(word) => (word.cast_unsigned(), 0),
            Key::Text(text) => {
                let mark = (hash as u32) | TEXT_KEY;
                let text = ManuallyDrop::new(text);

                (text.0.0.as_ptr() as u64, mark)
            }
            Key::Object(object) => {
                let object = ManuallyDrop::new(object);

                (object.0.as_ptr() as u64, hash as u32)
            }
        };

        Self { value, word, mark, next }
    }

    /// Whether the entry's key is an object, which the entry holds.
    #[inline]
    fn holds_object(&self) -> bool {
        self.mark != 0 && self.mark & TEXT_KEY == 0
    }

    /// The place an entry that was removed leaves.
    fn gone() -> Self {
        Self { value: [0; 2], word: 0, mark: 0, next: GONE }
    }

    #[inline]
    fn is_gone(&self) -> bool {
        self.next == GONE
    }

    #[inline]
    fn key(&self) -> KeyRef<'_> {
        let key = match NonNull::new(self.word as *mut Header) {
            Some(object) if self.mark & TEXT_KEY != 0 => Key::Text(Text(Reference(object))),
            Some(object) if self.mark != 0 => Key::Object(Reference(object)),
            _ => Key::Word(self.word.cast_signed()),
        };

        KeyRef(ManuallyDrop::new(key), PhantomData)
    }

    #[inline]
    pub(crate) fn pair(&self) -> Option<(KeyRef<'_>, &Slot)> {
        (!self.is_gone()).then(|| (self.key(), &self.value))
    }

    /// What picks the entry's chain: its key's [`Entries::hash`].
    #[inline]
    fn chained(&self) -> u64 {
        if self.mark == 0 { self.word } else { u64::from(self.mark) }
    }

    /// Whether the entry's key, a text, has the bytes of `text`. Out of line, so a table of `int`s has small loops.
    #[inline(never)]
    fn is_text(&self, text: &Text) -> bool {
        matches!(&*self.key(), Key::Text(held) if alike(held, text))
    }

    /// Whether the entry's key is `key`, whose hash is `hash`.
    #[inline]
    fn is(&self, hash: u64, key: &Key) -> bool {
        match key {
            Key::Word(word) => self.mark == 0 && self.word == word.cast_unsigned(),
            Key::Text(text) => {
                self.mark == ((hash as u32) | TEXT_KEY) && (self.word == text.0.0.as_ptr() as u64 || self.is_text(text))
            }
            Key::Object(object) => {
                self.mark == hash as u32 && matches!(&*self.key(), Key::Object(held) if held.same_key(object))
            }
        }
    }
}

impl Clone for Entry {
    fn clone(&self) -> Self {
        if self.mark != 0 {
            std::mem::forget(Key::clone(&self.key()));
        }

        Self { ..*self }
    }
}

impl Drop for Entry {
    #[inline]
    fn drop(&mut self) {
        if self.mark != 0 {
            drop(ManuallyDrop::into_inner(self.key().held()));
        }
    }
}

/// The place that ends a chain.
const END: u32 = u32::MAX;

/// The fewest entries a table that has one makes room for, as zend_hash.c's `HT_MIN_SIZE`.
const LEAST: usize = 8;

/// A `Map` or a `Set`: PHP's ordered hash table, laid out as Zend/zend_hash.c lays its own. It keeps its entries in the
/// order they were added, and leaves a gap where one was removed until it makes room again.
#[derive(Debug)]
#[repr(C)]
struct Entries {
    /// How many entries there are, which compiled code reads.
    length: usize,
    listed: Elements<Entry>,
    /// The place in `listed` of the first entry of each chain, a power of two of them, and none until the first
    /// entry.
    heads: Vec<u32>,
    /// Whether each value is a counted object, or the null of a `T?` of one.
    counted: bool,
    /// Whether each slot holds a PHP value of any type, whose own tag says whether it is counted.
    mixed: bool,
    /// The key PHP's `$array[] =` takes next.
    next: i64,
    /// The place in `listed` PHP's internal pointer stands at or before, or all of them once it passed the last.
    cursor: usize,
    /// How many gaps `listed` starts with, so a table that loses its first entry again and again finds the next at once.
    gaps: usize,
}

pub const KEYED: Layout = Layout {
    name: "Map and Set",
    offsets: &[
        offset_of!(Object<Entries>, header.holders),
        offset_of!(Object<Entries>, header.table),
        offset_of!(Object<Entries>, body.length),
    ],
    size: None,
};

/// The chain of `chains`, none or a power of two of them past one, that a hash is in: the top bits of its product with
/// 2^64 divided by the golden ratio, which every bit of the hash reaches. It is Fibonacci hashing, as the Linux kernel's
/// `hash_64` does it.
#[inline]
fn chain_of(hash: u64, chains: usize) -> usize {
    hash.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_shr(chains.leading_zeros() + 1) as usize
}

impl Entries {
    /// What an entry keeps of its key's hash: an int as it is, and a `string`'s as its mark.
    #[inline]
    fn hash(key: &Key) -> u64 {
        match key {
            Key::Word(word) => word.cast_unsigned(),
            Key::Text(text) => u64::from(text.key_hash() as u32 | TEXT_KEY),
            Key::Object(object) => u64::from(object.key_hash() as u32 & (OBJECT_KEY - 1) | OBJECT_KEY),
        }
    }

    /// The chain a hash is in, when the table has any.
    #[inline]
    fn chain(&self, hash: u64) -> usize {
        chain_of(hash, self.heads.len())
    }

    /// Where the key is. It is written into each caller, which knows what its keys are.
    #[inline(always)]
    fn place(&self, hash: u64, key: &Key) -> Option<usize> {
        let mut place = *self.heads.get(self.chain(hash))?;
        while place != END {
            let entry = &self.listed[place as usize];
            if entry.is(hash, key) {
                return Some(place as usize);
            }
            place = entry.next;
        }

        None
    }

    /// The value of the `int` `word`, which needs no [`Key`].
    #[inline]
    fn value_of(&self, word: i64) -> Option<&Slot> {
        let word = word.cast_unsigned();
        let mut place = *self.heads.get(self.chain(word))?;
        while place != END {
            let entry = &self.listed[place as usize];
            if entry.word == word && entry.mark == 0 {
                return Some(&entry.value);
            }
            place = entry.next;
        }

        None
    }

    /// Adds or replaces the key's value, and gives whether the key is new. The table takes the key and the value.
    fn put(&mut self, key: Key, value: Slot) -> bool {
        let hash = Self::hash(&key);
        if let Some(place) = self.place(hash, &key) {
            if crate::mixed::written_through(self.listed[place].value, value) {
                return false;
            }
            let held = std::mem::replace(&mut self.listed[place].value, value);
            if counts(self.counted, self.mixed, held) {
                release(held);
            }

            return false;
        }
        self.add(hash, key, value);

        true
    }

    /// Adds a key the table doesn't have, whose hash is `hash`. The table takes the key and the value.
    #[inline(always)]
    fn add(&mut self, hash: u64, key: Key, value: Slot) {
        if let Key::Word(word) = key {
            self.next = self.next.max(word.saturating_add(1));
        }
        if self.listed.len() == self.heads.len() {
            self.make_room();
        }
        let chain = self.chain(hash);
        let place = self.listed.len();
        self.listed.push(Entry::new(hash, key, value, self.heads[chain]));
        self.heads[chain] = place as u32;
        self.length += 1;
    }

    /// Takes the gaps out when they are more than one entry in 32, and else doubles the room, as
    /// `zend_hash_do_resize` does.
    #[cold]
    fn make_room(&mut self) {
        if self.listed.len() > self.length + (self.length >> 5) {
            let passed = self.listed.iter().take(self.cursor);
            self.cursor = passed.filter(|entry| !entry.is_gone()).count();
            self.listed.change(|listed| listed.retain(|entry| !entry.is_gone()));
            self.gaps = 0;
        } else {
            let room = (self.heads.len() * 2).max(LEAST);
            self.heads.resize(room, END);
            self.listed.change(|listed| listed.reserve_exact(room - listed.len()));
        }
        self.link();
    }

    /// Gives back the room past the one a table of this many entries takes, when it is most of it.
    fn fit(&mut self) {
        let room = self.listed.len().next_power_of_two().max(LEAST);
        if room * 4 <= self.heads.len() {
            self.heads = vec![END; room];
            self.listed.change(|listed| listed.shrink_to(room));
            self.link();
        }
    }

    /// Puts each entry into the chain of its key.
    fn link(&mut self) {
        self.heads.fill(END);
        let chains = self.heads.len();
        for (place, entry) in self.listed.iter_mut().enumerate() {
            if !entry.is_gone() {
                let head = &mut self.heads[chain_of(entry.chained(), chains)];
                entry.next = std::mem::replace(head, place as u32);
            }
        }
    }

    fn remove(&mut self, key: &Key) -> bool {
        let hash = Self::hash(key);
        let chain = self.chain(hash);
        let Some(&first) = self.heads.get(chain) else {
            return false;
        };
        let (mut before, mut place) = (END, first);
        while place != END {
            let entry = &self.listed[place as usize];
            if entry.is(hash, key) {
                let after = entry.next;
                match self.listed.get_mut(before as usize) {
                    Some(before) => before.next = after,
                    None => self.heads[chain] = after,
                }
                self.drop_at(place as usize);

                return true;
            }
            (before, place) = (place, entry.next);
        }

        false
    }

    /// Leaves a gap where the entry was, and takes off the gaps that then end the list.
    fn drop_at(&mut self, place: usize) {
        if !self.listed[place].is_gone() {
            let entry = std::mem::replace(&mut self.listed[place], Entry::gone());
            self.length -= 1;
            if counts(self.counted, self.mixed, entry.value) {
                release(entry.value);
            }
        }
        while self.listed.last().is_some_and(Entry::is_gone) {
            self.listed.change(Vec::pop);
        }
        if place == self.gaps {
            self.gaps += self.listed[place.min(self.listed.len())..].iter().take_while(|entry| entry.is_gone()).count();
        }
        self.gaps = self.gaps.min(self.listed.len());
    }
}

impl Body for Entries {
    const VISIT: Option<Visit> = Some(visit_entries);
}

/// Visits each value of a `Map` of counted objects.
unsafe extern "C" fn visit_entries(object: NonNull<Header>, each: Each, context: *mut c_void) {
    // SAFETY: only a `Map` or a `Set` has this visit in its table, and only the collector reads it now.
    let entries = unsafe { &mut object.cast::<Object<Entries>>().as_mut().body };
    let (counted, mixed) = (entries.counted, entries.mixed);
    for entry in entries.listed.iter_mut().filter(|entry| !entry.is_gone()) {
        if counts(counted, mixed, entry.value) {
            // SAFETY: the first word of a counted value's slot is its object or null.
            unsafe { each(entry.value.as_mut_ptr().cast::<*mut Header>(), context) };
        }
        if entry.holds_object() {
            // SAFETY: the word of an entry keyed by an object is that object.
            unsafe { each(std::ptr::from_mut(&mut entry.word).cast::<*mut Header>(), context) };
        }
    }
}

impl Clone for Entries {
    fn clone(&self) -> Self {
        for entry in self.listed.iter().filter(|entry| !entry.is_gone()) {
            if counts(self.counted, self.mixed, entry.value) {
                retain(entry.value);
            }
        }

        Self {
            length: self.length,
            cursor: self.cursor,
            gaps: self.gaps,
            listed: self.listed.clone(),
            heads: self.heads.clone(),
            counted: self.counted,
            mixed: self.mixed,
            next: self.next,
        }
    }
}

impl Drop for Entries {
    fn drop(&mut self) {
        if !self.counted && !self.mixed {
            return;
        }
        for entry in self.listed.iter().filter(|entry| !entry.is_gone()) {
            if counts(self.counted, self.mixed, entry.value) {
                release(entry.value);
            }
        }
    }
}

/// The least tag of a PHP value that is a counted object, which a `mixed` slot holds in its second word.
pub(crate) const COUNTED_TAG: u64 = 4;

/// Makes another holder of what a slot of a value of any type holds, for a copy of its two words.
#[inline]
pub(crate) fn hold(value: Slot) {
    if counts(false, true, value) {
        retain(value);
    }
}

/// Releases the holder a slot of a value of any type is.
pub fn give_up(value: Slot) {
    if counts(false, true, value) {
        release(value);
    }
}

fn counts(counted: bool, mixed: bool, value: Slot) -> bool {
    counted || (mixed && value[1] >= COUNTED_TAG)
}

/// The object a slot of a counted value holds, none for a null `T?`, without taking its holder.
fn held(value: Slot) -> ManuallyDrop<Option<Reference>> {
    // A `Reference` is one pointer, and an absent one is all zero.
    ManuallyDrop::new(NonNull::new(value[0] as *mut Header).map(Reference))
}

fn retain(value: Slot) {
    std::mem::forget(Option::<Reference>::clone(&held(value)));
}

fn release(value: Slot) {
    drop(ManuallyDrop::into_inner(held(value)));
}

/// The highest number any object of the process has taken, so no two objects that live at once share one.
#[unsafe(export_name = "sharp_handles_last")]
static LAST_HANDLE: AtomicU32 = AtomicU32::new(0);

/// This thread's numbers of its objects, as `handles.c` lays them out and compiled code reads them.
#[repr(C)]
struct Handles {
    count: u32,
    room: u32,
    back: *mut u32,
}

pub const HANDLES: Layout = Layout {
    name: "handles",
    offsets: &[offset_of!(Handles, count), offset_of!(Handles, room), offset_of!(Handles, back)],
    size: Some(size_of::<Handles>()),
};

unsafe extern "C" {
    safe fn sharp_handles_here() -> *mut Handles;
    safe fn sharp_handles_grow_list(list: *mut Handles);
}

/// This thread's own list of object numbers.
pub(crate) fn handles_here() -> *mut c_void {
    sharp_handles_here().cast()
}

/// Runs `with` on the list this thread takes object numbers from: its own, or the one the threads of a `parallel()`
/// share, one thread at a time.
fn with_handles<T>(with: impl FnOnce(*mut Handles) -> T) -> T {
    static SHARED_LIST: Mutex<()> = Mutex::new(());

    let Some(list) = parallel::numbers() else {
        return with(sharp_handles_here());
    };
    let _one = SHARED_LIST.lock().unwrap_or_else(PoisonError::into_inner);

    with(list.cast())
}

/// A number for a new object, which compiled code asks for while a `parallel()` runs.
#[unsafe(export_name = "sharp_number_take")]
#[must_use]
pub extern "C" fn take_handle() -> u32 {
    with_handles(|list| {
        // SAFETY: no other reference to the list lives.
        let handles = unsafe { &mut *list };
        if handles.count == 0 {
            LAST_HANDLE.fetch_add(1, Ordering::Relaxed) + 1
        } else {
            handles.count -= 1;
            // SAFETY: `back` holds `count` numbers that were given.
            let slot = unsafe { handles.back.add(handles.count as usize) };
            // SAFETY: the slot holds the number.
            unsafe { slot.read() }
        }
    })
}

/// Gives the number of a freed object back, which compiled code asks for while a `parallel()` runs.
#[unsafe(export_name = "sharp_number_give")]
pub extern "C" fn give_handle(handle: u32) {
    with_handles(|list| {
        // SAFETY: no other reference to the list lives.
        let handles = unsafe { &*list };
        if handles.count == handles.room {
            sharp_handles_grow_list(list);
        }
        // SAFETY: as above, and `grow`, which writes the list, has returned.
        let handles = unsafe { &mut *list };
        // SAFETY: `back` has room for one more than it holds.
        let slot = unsafe { handles.back.add(handles.count as usize) };
        // SAFETY: the slot is inside `back`.
        unsafe { slot.write(handle) };
        handles.count += 1;
    });
}

/// The flag of a numbered object that a `WeakMap` holds as a key, which compiled code reads as any flag at all.
const WATCHED: u32 = 1;

/// The flag of a numbered object whose `__destruct` has yet to run.
const ARMED: u32 = 2;

/// The word of a numbered object, right after its header: PHP's number of it, or 0 before it takes one, then its flags.
#[repr(C)]
struct Number {
    handle: Cell<u32>,
    flags: Cell<u32>,
}

impl Number {
    fn take() -> Self {
        Self { handle: Cell::new(take_handle()), flags: Cell::new(0) }
    }

    const fn none() -> Self {
        Self { handle: Cell::new(0), flags: Cell::new(0) }
    }

    /// Has the maps and the weak references that name the object let go of it, which PHP does before the object drops
    /// what it holds, so no `__destruct` that drop runs can reach it.
    fn forget(&self) {
        let (handle, flags) = (self.handle.get(), self.flags.get());
        if handle != 0 && flags & WATCHED != 0 {
            self.flags.set(flags & !WATCHED);
            crate::classes::weak_map::sharp_weak_freed(handle);
        }
    }

    /// Gives the number back, once the object dropped what it held, so an object it alone held gives its own first, as
    /// PHP frees one.
    fn give(&self) {
        self.forget();
        let handle = self.handle.replace(0);
        if handle == 0 {
            return;
        }
        self.flags.set(0);
        give_handle(handle);
    }
}

/// What an object of a class the interpreter runs holds: its class, and one value of any type for each field.
#[repr(C)]
struct Fields {
    number: Number,
    class: u32,
    /// What the table of names knows the class by.
    declared: u32,
    values: Vec<Cell<Slot>>,
}

/// An object of `Fields` whose one field is the array of the properties the program gave it.
static DYNAMIC: Table = Table {
    free: free_fields,
    visit: Some(visit_fields),
    numbered: 1,
    json: None,
    keyed: None,
    value: 0,
    shared: free_fields,
};

static FIELDS: Table = Table {
    free: free_fields,
    visit: Some(visit_fields),
    numbered: 1,
    json: None,
    keyed: None,
    value: 0,
    shared: free_fields,
};

/// Frees an object of `Fields` that has no holder, unless its `__destruct` gives it one.
unsafe extern "C" fn free_fields(object: NonNull<Header>) {
    // SAFETY: the object is live, and this is what frees it.
    if !unsafe { crate::destructors::sharp_destruct(object) } {
        // SAFETY: only an object of `Fields` has this free in its table.
        unsafe { Object::<Fields>::free(object) };
    }
}

/// Visits each field that holds a counted value.
unsafe extern "C" fn visit_fields(object: NonNull<Header>, each: Each, context: *mut c_void) {
    // SAFETY: only an object of `Fields` has this visit in its table.
    let fields = unsafe { &object.cast::<Object<Fields>>().as_ref().body };
    for value in fields.values.iter().filter(|value| counts(false, true, value.get())) {
        // SAFETY: the first word of a counted value's slot is its object or null.
        unsafe { each(value.as_ptr().cast::<*mut Header>(), context) };
    }
}

impl Body for Fields {
    const VISIT: Option<Visit> = Some(visit_fields);
}

impl Drop for Fields {
    fn drop(&mut self) {
        self.number.forget();
        for value in self.values.iter().map(Cell::get).filter(|value| counts(false, true, *value)) {
            release(value);
        }
        self.number.give();
    }
}

/// What an object of a class the interpreter runs holds in place of fields, such as a generator's registers.
pub trait Kept: Any {
    /// Calls `seen` on each value it holds, which the cycle collector follows.
    fn values(&mut self, seen: &mut dyn FnMut(&mut Mixed));

    /// Whether code of its own has yet to run before it is freed, such as a generator's open `finally`.
    fn closes(&self) -> bool;

    /// Runs that code, once.
    fn close(&mut self);
}

/// An object that keeps what it holds itself, which is out of it while its own code runs.
#[repr(C)]
struct Own {
    number: Number,
    declared: u32,
    kept: Cell<Option<Box<dyn Kept>>>,
}

impl Drop for Own {
    fn drop(&mut self) {
        drop(self.kept.take());
        self.number.give();
    }
}

static OWN: Table = Table {
    free: Object::<Own>::free,
    visit: Some(visit_own),
    numbered: 1,
    json: None,
    keyed: None,
    value: 0,
    shared: Object::<Own>::free,
};

unsafe extern "C" fn visit_own(object: NonNull<Header>, each: Each, context: *mut c_void) {
    // SAFETY: only an object of `Own` has this visit in its table, and only the collector reads it now.
    let own = unsafe { &mut object.cast::<Object<Own>>().as_mut().body };
    if let Some(kept) = own.kept.get_mut() {
        kept.values(&mut |value| {
            if let Some(slot) = counted_slot(value) {
                // SAFETY: the slot is one of the object's own.
                unsafe { each(slot, context) };
            }
        });
    }
}

/// A holder of the object, where it has code to run before it is freed.
///
/// # Safety
///
/// `object` is live, and nothing else reads it now.
pub(crate) unsafe fn closing(object: NonNull<Header>) -> Option<Reference> {
    let held = std::mem::ManuallyDrop::new(Reference(object));
    if held.armed() {
        return Some(Reference::clone(&held));
    }
    // SAFETY: the caller's contract above.
    let table = unsafe { &object.as_ref().table };
    if !std::ptr::eq(table.get(), &raw const OWN) {
        return None;
    }
    // SAFETY: only an object of `Own` has this table.
    let own = unsafe { &mut object.cast::<Object<Own>>().as_mut().body };
    let closes = own.kept.get_mut().as_ref().is_some_and(|kept| kept.closes());

    closes.then(|| Reference::clone(&std::mem::ManuallyDrop::new(Reference(object))))
}

impl Body for Own {
    const VISIT: Option<Visit> = Some(visit_own);
}

impl Reference {
    /// A new object that keeps `kept`. `declared` is what the table of names knows its class by.
    #[must_use]
    pub fn keeping(declared: u32, kept: Box<dyn Kept>) -> Self {
        let header = Header { holders: AtomicI64::new(1), table: Cell::new(&OWN) };
        let body = Own { number: Number::take(), declared, kept: Cell::new(Some(kept)) };
        let object = Object { header, body };

        Self(NonNull::from(Box::leak(Box::new(object))).cast())
    }

    fn own_body(&self) -> Option<&Own> {
        // SAFETY: only an object of `Own` has this table.
        std::ptr::eq(self.header().table.get(), &raw const OWN).then(|| unsafe { self.body::<Own>() })
    }

    /// What an object `keeping` made keeps, which its own code takes out while it runs.
    #[must_use]
    pub fn kept(&self) -> Option<&Cell<Option<Box<dyn Kept>>>> {
        self.own_body().map(|own| &own.kept)
    }

    /// Runs what `keeping`'s object has to run before it is freed.
    pub(crate) fn close(&self) {
        if self.armed() {
            // SAFETY: this holder keeps the object live.
            unsafe { crate::destructors::sharp_destruct(self.0) };
        } else if let Some(cell) = self.kept()
            && let Some(mut kept) = cell.take()
        {
            kept.close();
            cell.set(Some(kept));
        }
    }

    /// A new object of the class, whose fields are null. `declared` is what the table of names knows the class by.
    #[must_use]
    pub fn instance(class: u32, declared: u32, fields: usize) -> Self {
        let header = Header { holders: AtomicI64::new(1), table: Cell::new(&FIELDS) };
        let values = std::iter::repeat_with(|| Cell::new(Mixed::Null.into_slot())).take(fields).collect();
        // The class no program has, `u32::MAX`, marks an unset variable, which is no object of PHP's.
        let number = if class == u32::MAX { Number::none() } else { Number::take() };
        let object = Object { header, body: Fields { number, class, declared, values } };

        Self(NonNull::from(Box::leak(Box::new(object))).cast())
    }

    /// A new object that holds the properties the program gives it.
    pub(crate) fn dynamic() -> Self {
        let header = Header { holders: AtomicI64::new(1), table: Cell::new(&DYNAMIC) };
        let values = vec![Cell::new(Mixed::Array(crate::mixed::Array::new()).into_slot())];
        let object = Object { header, body: Fields { number: Number::take(), class: 0, declared: 0, values } };

        Self(NonNull::from(Box::leak(Box::new(object))).cast())
    }

    fn held_properties(&self) -> Option<&Cell<Slot>> {
        let dynamic = std::ptr::eq(self.header().table.get(), &raw const DYNAMIC);

        // SAFETY: only an object of `Fields` has this table.
        dynamic.then(|| unsafe { self.body::<Fields>() }).and_then(|fields| fields.values.first())
    }

    /// The properties of an object `dynamic` made.
    pub(crate) fn properties(&self) -> Option<crate::mixed::Array> {
        match Mixed::clone(&crate::mixed::borrowed(&self.held_properties()?.get())) {
            Mixed::Array(properties) => Some(properties),
            _ => None,
        }
    }

    /// Reads the properties of an object `dynamic` made where they are, or gives none for any other object.
    pub(crate) fn with_properties<R>(&self, read: impl FnOnce(&crate::mixed::Array) -> R) -> Option<R> {
        match &*crate::mixed::borrowed(&self.held_properties()?.get()) {
            Mixed::Array(properties) => Some(read(properties)),
            _ => None,
        }
    }

    /// Changes the properties of an object `dynamic` made, and says whether it is one.
    pub(crate) fn edit_properties(&self, edit: impl FnOnce(&mut crate::mixed::Array)) -> bool {
        let Some(held) = self.held_properties() else {
            return false;
        };
        let slot = held.replace(Mixed::Null.into_slot());
        let taken = std::mem::ManuallyDrop::into_inner(crate::mixed::borrowed(&slot));
        let Mixed::Array(mut properties) = taken else {
            return false;
        };
        edit(&mut properties);
        held.set(Mixed::Array(properties).into_slot());

        true
    }

    /// PHP's number of an object of a numbered table that has taken one.
    pub(crate) fn handle(&self) -> Option<u32> {
        if self.header().table.get().numbered == 0 {
            return None;
        }
        // SAFETY: a numbered object holds its `Number` right after its header.
        let number = unsafe { self.body::<Number>() }.handle.get();

        (number != 0).then_some(number)
    }

    fn fields(&self) -> Option<&Fields> {
        // SAFETY: only an object of `Fields` has this table.
        std::ptr::eq(self.header().table.get(), &raw const FIELDS).then(|| unsafe { self.body::<Fields>() })
    }

    /// The class of an object `instance` made.
    #[must_use]
    pub fn class(&self) -> Option<u32> {
        self.fields().map(|fields| fields.class)
    }

    /// What the table of names knows the class of an object `instance` or `keeping` made by.
    #[must_use]
    pub fn declared(&self) -> Option<u32> {
        self.fields().map(|fields| fields.declared).or_else(|| self.own_body().map(|own| own.declared))
    }

    /// The field of an object `instance` made.
    #[must_use]
    pub fn field(&self, at: usize) -> Option<Mixed> {
        let slot = self.fields()?.values.get(at)?.get();

        Some(Mixed::clone(&crate::mixed::borrowed(&slot)))
    }

    /// Whether the field of an object `instance` made has been written.
    #[must_use]
    pub fn field_is_written(&self, at: usize) -> Option<bool> {
        let held = self.fields()?.values.get(at)?.get();

        Some(crate::names::Words::from_slot(held).is_written())
    }

    /// Leaves the field holding nothing, which reads as null and no listing of the object's properties gives.
    #[must_use]
    pub fn unwrite_field(&self, at: usize) -> Option<()> {
        self.set_field(at, Mixed::Null)?;
        self.fields()?.values.get(at)?.set(crate::names::Words::unwritten().into_slot());

        Some(())
    }

    /// Writes the field of an object `instance` made, which every holder of the object reads from now on.
    #[must_use]
    pub fn set_field(&self, at: usize, value: Mixed) -> Option<()> {
        let old = self.fields()?.values.get(at)?.replace(value.into_slot());
        if counts(false, true, old) {
            release(old);
        }

        Some(())
    }
}

/// A `Map` or a `Set`, one pointer as a `List` is, whose keys and values compiled code knows the types of.
#[repr(transparent)]
#[derive(Debug, Clone)]
pub struct Keyed(Reference);

impl Keyed {
    /// The table as a `List` of counted values holds it.
    pub(crate) fn into_reference(self) -> Reference {
        self.0
    }

    #[must_use]
    pub fn new(counted: bool) -> Self {
        Self(Reference::new(Entries {
            length: 0,
            listed: Elements::new(Vec::new()),
            heads: Vec::new(),
            counted,
            mixed: false,
            next: i64::MIN,
            cursor: 0,
            gaps: 0,
        }))
    }

    /// A table whose slots hold PHP values of any type, as `mixed` writes them.
    pub(crate) fn of_mixed() -> Self {
        let mut table = Self::new(false);
        table.own().mixed = true;
        table.0.header().table.set(&ENTRIES.green);

        table
    }

    /// How many entries there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries().length
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The int key past the largest there was, and 0 for a table that had none.
    pub(crate) fn next_key(&self) -> i64 {
        match self.entries().next {
            i64::MIN => 0,
            next => next,
        }
    }

    pub(crate) fn set_next_key(&mut self, next: i64) {
        self.own().next = next;
    }

    /// The first entry, or the last.
    pub(crate) fn end(&self, last: bool) -> Option<(KeyRef<'_>, &Slot)> {
        let mut entries = self.iter();

        if last { entries.next_back() } else { entries.next() }
    }

    /// The first entry at or after `position`, and where it is.
    #[inline]
    pub(crate) fn entry_from(&self, position: usize) -> Option<(usize, KeyRef<'_>, &Slot)> {
        let listed = self.entries().listed.get(position..)?;

        listed
            .iter()
            .enumerate()
            .find_map(|(offset, entry)| entry.pair().map(|(key, value)| (position + offset, key, value)))
    }

    pub(crate) fn cursor(&self) -> usize {
        self.entries().cursor
    }

    pub(crate) fn set_cursor(&mut self, cursor: usize) {
        self.own().cursor = cursor;
    }

    /// The place of the last entry before `position`.
    pub(crate) fn entry_before(&self, position: usize) -> Option<usize> {
        let listed = &self.entries().listed;

        listed[..position.min(listed.len())].iter().rposition(|entry| !entry.is_gone())
    }

    /// The entries as they lie, those removed among them.
    pub(crate) fn listed(&self) -> &[Entry] {
        &self.entries().listed
    }

    fn entries(&self) -> &Entries {
        // SAFETY: a `Keyed` refers to an object whose body is `Entries`.
        unsafe { self.0.body() }
    }

    /// What the object holds, once no other holder reads it: a table with other holders becomes a copy first.
    #[inline]
    fn own(&mut self) -> &mut Entries {
        // SAFETY: a `Keyed` refers to an object whose body is `Entries`.
        unsafe { self.0.own() }
    }

    /// The value of the key, or none.
    #[must_use]
    #[inline]
    pub fn find(&self, key: &Key) -> Option<&Slot> {
        let entries = self.entries();
        let place = entries.place(Entries::hash(key), key)?;

        Some(&entries.listed[place].value)
    }

    /// Where the key's entry stands, or none.
    pub(crate) fn place(&self, key: &Key) -> Option<usize> {
        self.entries().place(Entries::hash(key), key)
    }

    /// Writes the value of the entry at `place`, which holds no array and no object before and after it.
    pub(crate) fn replace_at(&mut self, place: usize, value: Slot) {
        let table = self.own();
        let held = std::mem::replace(&mut table.listed[place].value, value);
        if counts(table.counted, table.mixed, held) {
            release(held);
        }
    }

    /// [`Keyed::find`], which looks at `place` first and leaves the key's place there. Tables of one shape, as the rows
    /// a query gives are, hold a key in the same place, and no hash is looked up there.
    #[inline(always)]
    pub(crate) fn find_near(&self, key: &Key, place: &mut usize) -> Option<&Slot> {
        let entries = self.entries();
        if let Some(entry) = entries.listed.get(*place)
            && !entry.is_gone()
            && *entry.key() == *key
        {
            return Some(&entry.value);
        }
        *place = entries.place(Entries::hash(key), key)?;

        Some(&entries.listed[*place].value)
    }

    /// Each entry of a `Map<string, string>`, its value held once more.
    pub(crate) fn strings(&self) -> impl Iterator<Item = (Text, Text)> {
        self.iter().filter_map(|(key, value)| match &*key {
            Key::Text(name) => {
                retain(*value);

                ManuallyDrop::into_inner(held(*value)).map(|value| (name.clone(), Text(value)))
            }
            Key::Word(_) => None,
            Key::Object(_) => None,
        })
    }

    /// The entries, in the order they were added.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = (KeyRef<'_>, &Slot)> {
        let entries = self.entries();

        entries.listed[entries.gaps..].iter().filter_map(Entry::pair)
    }

    /// What `read` gives of each entry in the order they were added, or of the one at the index `only`.
    fn read<T>(&self, only: Option<usize>, read: impl Fn(&Entry) -> T) -> Vec<T> {
        let entries = self.entries();
        let listed = &entries.listed[entries.gaps..];
        // Where no gap stands between the entries, each is at its own index.
        if listed.len() == entries.length {
            return only.map_or(listed, |index| &listed[index..=index]).iter().map(read).collect();
        }
        let (skipped, count) = only.map_or((0, entries.length), |index| (index, 1));
        let mut given = Vec::with_capacity(count);
        given.extend(listed.iter().filter(|entry| !entry.is_gone()).skip(skipped).take(count).map(read));

        given
    }

    /// Makes room for `entries` in an empty table.
    pub(crate) fn reserve(&mut self, entries: usize) {
        if entries > 0 {
            let table = self.own();
            debug_assert!(table.listed.is_empty(), "only an empty table has no chain to build again");
            let room = entries.next_power_of_two().max(LEAST);
            table.heads = vec![END; room];
            table.listed.change(|listed| listed.reserve_exact(room));
        }
    }

    /// The value of the key, when the table has it. A table with other holders becomes a copy first.
    pub(crate) fn find_mut(&mut self, key: &Key) -> Option<&mut Slot> {
        let entries = self.own();
        let place = entries.place(Entries::hash(key), key)?;

        Some(&mut entries.listed[place].value)
    }

    /// Fills an empty table with entries whose keys all differ, at their whole size, so no key is looked up. The table
    /// takes the keys and the values.
    pub(crate) fn fill(&mut self, entries: impl ExactSizeIterator<Item = (Key, Slot)>) {
        let mut cyclic = false;
        let table = self.own();
        debug_assert!(table.listed.is_empty(), "only an empty table is filled");
        let room = entries.len().next_power_of_two().max(LEAST);
        table.heads = vec![END; room];
        table.listed.change(|listed| listed.reserve_exact(room));
        for (key, value) in entries {
            cyclic |= slot_can_cycle(&value);
            if let Key::Word(word) = key {
                table.next = table.next.max(word.saturating_add(1));
            }
            let hash = Entries::hash(&key);
            let chain = table.chain(hash);
            let place = table.listed.len() as u32;
            table.listed.push(Entry::new(hash, key, value, table.heads[chain]));
            table.heads[chain] = place;
        }
        table.length = table.listed.len();
        if table.mixed && cyclic {
            self.0.colour_as(&ENTRIES);
        }
    }

    /// Whether a cycle can run through the table.
    pub(crate) fn can_cycle(&self) -> bool {
        !self.0.is_green(&ENTRIES)
    }

    /// A table that holds an array, an object or a shared value can be in a cycle from then on.
    pub(crate) fn colour(&self) {
        self.0.colour_as(&ENTRIES);
    }

    /// Gives up a key and a value the table was to hold, and holds neither.
    fn discard(&self, key: Key, value: Slot) {
        let entries = self.entries();
        let mut gone = if entries.mixed { Self::of_mixed() } else { Self::new(entries.counted) };
        gone.put(key, value);
    }

    /// Adds or replaces the key's value, and gives whether the key is new.
    pub fn put(&mut self, key: Key, value: Slot) -> bool {
        let entries = self.own();
        let cyclic = entries.mixed && slot_can_cycle(&value) || matches!(key, Key::Object(_));
        let new = entries.put(key, value);
        if cyclic {
            self.0.colour_as(&ENTRIES);
        }

        new
    }

    pub fn remove(&mut self, key: &Key) -> bool {
        // A table with no such key stays shared.
        self.find(key).is_some() && self.own().remove(key)
    }

    pub fn clear(&mut self) {
        let empty = if self.entries().mixed { Self::of_mixed() } else { Self::new(self.entries().counted) };
        drop(std::mem::replace(self, empty));
    }
}

/// What builds a `Map` or a `Set` whole, and never key by key.
pub mod whole;

/// The key a property's name is, without taking a holder of it.
pub(crate) fn name_key(name: &Text) -> ManuallyDrop<Key> {
    // SAFETY: the copy is never dropped, so the text keeps the holders it has.
    ManuallyDrop::new(Key::Text(unsafe { std::ptr::read(name) }))
}

/// What the word compiled code passes as a key is: a number, a `string`'s pointer, or an object's.
const INT: u8 = 0;
const TEXT: u8 = 1;
const OBJECT: u8 = 2;

/// The key compiled code passes as one word, which `kind` says what it is of. The caller stays its holder.
fn borrowed(kind: u8, word: i64) -> ManuallyDrop<Key> {
    ManuallyDrop::new(owned(kind, word))
}

/// The key compiled code passes as one word, whose holder the table becomes.
fn owned(kind: u8, word: i64) -> Key {
    match NonNull::new(word as *mut Header) {
        Some(object) if kind == TEXT => Key::Text(Text(Reference(object))),
        Some(object) if kind == OBJECT => {
            let object = Reference(object);
            // An enum's case is its one object, and so its own word.
            match object.header().table.get().keyed {
                Some(_) => Key::Object(object),
                None => {
                    std::mem::forget(object);

                    Key::Word(word)
                }
            }
        }
        _ => Key::Word(word),
    }
}

/// The slot at `index`, or an unused one for a `Set`, whose `values` are null.
///
/// # Safety
///
/// `values` is null, or has a slot at `index`.
unsafe fn slot(values: *const Slot, index: usize) -> Slot {
    if values.is_null() {
        return [0; 2];
    }
    // SAFETY: the caller's contract above.
    let value = unsafe { values.add(index) };

    // SAFETY: the slot is there to read.
    unsafe { value.read() }
}

/// The slot of the `List` at `index`, inside the `List`, which becomes a copy first when it has other holders.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_element(list: &mut List<Reference>, index: i64) -> *mut Reference {
    let index = usize::try_from(index).unwrap_or(usize::MAX);

    &raw mut list.own()[index]
}

/// The text that stands for a `Set` where it is a key: its elements in order, each with where it ends.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_set_key(set: ManuallyDrop<Keyed>) -> Text {
    let mut elements: Vec<Vec<u8>> = set
        .iter()
        .map(|(key, _)| match &*key {
            Key::Word(word) => format!("{word};").into_bytes(),
            Key::Text(text) => [format!("{}:", text.len()).as_bytes(), &**text].concat(),
            Key::Object(_) => no_object_key(),
        })
        .collect();
    elements.sort_unstable();

    Text::new(elements.concat())
}

/// The `Map` or the `Set` of the `count` entries at `keys` and `values`, whose holder it becomes.
///
/// # Safety
///
/// `keys` points at `count` keys, and `values` at `count` slots, or is null for a `Set`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_table_new(
    keys: *const i64,
    values: *const Slot,
    count: usize,
    kind: u8,
    values_are: u8,
) -> Keyed {
    // 0 for values with no holder to count, 1 for counted ones, 2 for values of any type.
    let mut table = if values_are == 2 { Keyed::of_mixed() } else { Keyed::new(values_are == 1) };
    for index in 0..count {
        // SAFETY: the caller's contract above.
        let key = unsafe { keys.add(index) };
        // SAFETY: the key is there to read.
        let key = unsafe { key.read() };
        // SAFETY: the caller's contract above.
        let value = unsafe { slot(values, index) };
        table.put(owned(kind, key), value);
    }

    table
}

/// The `Map` of the `count` entries at `keys` and `values`, whose holder it becomes, each key an `int` or a `string`
/// held as a value of any type.
///
/// # Safety
///
/// `keys` points at `count` values of any type, and `values` at `count` slots.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_table_new_any_keyed(
    keys: *const Slot,
    values: *const Slot,
    count: usize,
    values_are: u8,
) -> Keyed {
    let mut table = if values_are == 2 { Keyed::of_mixed() } else { Keyed::new(values_are == 1) };
    for index in 0..count {
        // SAFETY: the caller's contract above.
        let key = unsafe { keys.add(index) };
        // SAFETY: the key is there to read.
        let [word, tag] = unsafe { key.read() };
        // SAFETY: the caller's contract above.
        let value = unsafe { slot(values, index) };
        table.put(owned(u8::from(tag == crate::mixed::STRING), word.cast_signed()), value);
    }

    table
}

/// The slot of the key's value, or null when the table has no such key.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_table_find(table: ManuallyDrop<Keyed>, key: i64, kind: u8) -> *const Slot {
    let found = if kind == INT { table.entries().value_of(key) } else { table.find(&borrowed(kind, key)) };

    found.map_or(std::ptr::null(), std::ptr::from_ref)
}

/// Adds or replaces a key of the table the slot holds, which takes the key and the value.
///
/// # Safety
///
/// `value` points at a slot, or is null for a `Set`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_table_put(table: &mut Keyed, key: i64, kind: u8, value: *const Slot) -> bool {
    // SAFETY: the caller's contract above.
    let value = unsafe { slot(value, 0) };

    let key = owned(kind, key);
    if matches!(key, Key::Object(_)) {
        let _ = table.find(&key);
        if crate::throw::pending() {
            table.discard(key, value);

            return false;
        }
    }
    table.put(key, value)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_table_remove(table: &mut Keyed, key: i64, kind: u8) -> bool {
    table.remove(&borrowed(kind, key))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_table_clear(table: &mut Keyed) {
    table.clear();
}

/// The `List` of the keys, in the order they were added.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_table_keys(table: ManuallyDrop<Keyed>, kind: u8) -> Reference {
    keys_of(&table, None, kind)
}

/// The `List` of the one key at an index the table has.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_table_key_at(table: ManuallyDrop<Keyed>, kind: u8, index: usize) -> Reference {
    keys_of(&table, Some(index), kind)
}

/// The `List` of every key, or of the one at an index. A table's keys are all of one kind.
fn keys_of(table: &Keyed, only: Option<usize>, kind: u8) -> Reference {
    // A `string` and an object are counted, and a case needs no count.
    if kind == TEXT {
        let keys = table.read(only, |entry| match Key::clone(&entry.key()) {
            Key::Text(text) => text.0,
            Key::Object(object) => object,
            Key::Word(_) => panic!("a key of a table of texts is a number"),
        });

        return List::new(keys).0;
    }
    let key = |entry: &Entry| {
        if entry.mark != 0 {
            // The list is another holder of an object.
            std::mem::forget(Key::clone(&entry.key()));
        }

        entry.word.cast_signed()
    };

    List::new(table.read(only, key)).0
}

/// The `List` of the keys of a `Map` whose keys are of both kinds, each as a value of any type, in the order they were
/// added.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_table_any_keys(table: ManuallyDrop<Keyed>) -> Reference {
    let keys = table.iter().map(|(key, _)| {
        Held(match &*key {
            Key::Word(word) => Mixed::Int(*word).into_slot(),
            Key::Text(text) => Mixed::String(text.clone()).into_slot(),
            Key::Object(object) => Mixed::Object(object.clone()).into_slot(),
        })
    });

    List::new(keys.collect::<Vec<_>>()).0
}

/// Whether two `Set`s hold the same elements, in any order.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_set_equals(one: ManuallyDrop<Keyed>, two: ManuallyDrop<Keyed>) -> bool {
    one.len() == two.len() && one.iter().all(|(key, _)| two.find(&key).is_some())
}

/// Whether two `List`s of values of any type hold identical values, in order.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_any_list_equals(one: ManuallyDrop<List<Held>>, two: ManuallyDrop<List<Held>>) -> bool {
    // SAFETY: compiled code gives two `List`s of values of any type.
    let held = |list: &ManuallyDrop<List<Held>>| unsafe { boxed(std::ptr::from_ref(list).cast(), b"La") };

    held(&one).identical(&held(&two))
}

/// Whether two `Map`s hold the same keys, in any order, each with an equal value, where `kind` is 0 for `int` values,
/// 1 for `float`, 2 for `bool` and 3 for `string`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_map_equals(one: ManuallyDrop<Keyed>, two: ManuallyDrop<Keyed>, kind: i64) -> bool {
    let shape: &[u8] = match kind {
        0 => b"i",
        1 => b"f",
        2 => b"b",
        _ => b"s",
    };
    // SAFETY: compiled code gives the shape the slots of both tables hold.
    let value = |slot: &Slot| unsafe { boxed(slot.as_ptr().cast(), shape) };

    one.len() == two.len()
        && one.iter().all(|(key, first)| {
            two.find(&key).is_some_and(|second| match (value(first), value(second)) {
                (Mixed::Int(first), Mixed::Int(second)) => first == second,
                (Mixed::Float(first), Mixed::Float(second)) => first == second,
                (Mixed::Bool(first), Mixed::Bool(second)) => first == second,
                (Mixed::String(first), Mixed::String(second)) => *first == *second,
                _ => false,
            })
        })
}

/// The `List` of the values, in the order their keys were added, each of `size` bytes: 1 for a `bool`, else 8.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_table_values(table: ManuallyDrop<Keyed>, size: usize) -> Reference {
    values_of(&table, None, size)
}

/// The `List` of the one value at an index the table has, of `size` bytes as in [`sharp_table_values`].
#[unsafe(no_mangle)]
pub extern "C" fn sharp_table_value_at(table: ManuallyDrop<Keyed>, size: usize, index: usize) -> Reference {
    values_of(&table, Some(index), size)
}

/// The `List` of every value, or of the one at an index. A null of a `T?` of an object is left out.
fn values_of(table: &Keyed, only: Option<usize>, size: usize) -> Reference {
    let entries = table.entries();
    if entries.mixed {
        return List::new(table.read(only, |entry| Held::taking(entry.value))).0;
    }
    if entries.counted {
        let whole = Cell::new(true);
        let values = table.read(only, |entry| {
            let value = Option::<Reference>::clone(&held(entry.value));
            whole.set(whole.get() & value.is_some());

            value
        });
        if !whole.get() {
            return List::new(values.into_iter().flatten().collect()).0;
        }
        let mut values = ManuallyDrop::new(values);
        let (first, length, room) = (values.as_mut_ptr(), values.len(), values.capacity());

        // SAFETY: each value is some, and a `Reference` is one pointer, as is an `Option` that holds one.
        return List::new(unsafe { Vec::from_raw_parts(first.cast::<Reference>(), length, room) }).0;
    }
    if size == 1 {
        return List::new(table.read(only, |entry| entry.value[0] & 0xff != 0)).0;
    }

    List::new(table.read(only, |entry| entry.value[0].cast_signed())).0
}

/// The message of a read or a write of a `List` at an index it does not have.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_undefined_key(index: i64) -> Text {
    Text::new(format!("Undefined array key {index}").into_bytes())
}

/// `$text[$at] = $byte`.
///
/// The first byte of `byte` goes to `at`, counted from the end where `at` is negative. Spaces fill up to a place past
/// the end, and a place before the start changes nothing.
///
/// # Panics
///
/// Panics where `byte` is empty.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_set_offset(text: ManuallyDrop<Text>, at: i64, byte: ManuallyDrop<Text>) -> Text {
    let Some(&byte) = byte.first() else {
        panic!("Cannot assign an empty string to a string offset");
    };
    let mut bytes = text.to_vec();
    let length = i64::try_from(bytes.len()).unwrap_or(i64::MAX);
    let place = if at < 0 { length.saturating_add(at) } else { at };
    if let Ok(place) = usize::try_from(place) {
        if place >= bytes.len() {
            bytes.resize(place + 1, b' ');
        }
        bytes[place] = byte;
    }

    Text::new(bytes)
}

/// The function a closure runs, which takes the closure, as a method takes its object, then the argument.
pub type Code<A, R> = unsafe extern "C" fn(Reference, A) -> R;

/// A closure from an `A` to an `R`: an object that holds its function, then what the function captured.
#[repr(transparent)]
#[derive(Debug)]
pub struct Closure<A, R>(Reference, PhantomData<Code<A, R>>);

#[repr(C)]
struct Captured<A, R, C> {
    code: Code<A, R>,
    captured: C,
}

impl<A: 'static, R: 'static, C: 'static> Body for Captured<A, R, C> {}

impl<A: 'static, R: 'static> Closure<A, R> {
    #[must_use]
    pub fn new<C>(code: Code<A, R>, captured: C) -> Self
    where
        C: 'static,
    {
        Self(Reference::new(Captured { code, captured }), PhantomData)
    }

    /// Calls the closure's function, with no other code between.
    pub fn call(&self, argument: A) -> R {
        // SAFETY: the body of a closure's object starts with its `Code<A, R>`.
        let code: &Code<A, R> = unsafe { self.0.body() };

        // SAFETY: the function takes this closure, which it releases, and an argument of its own type.
        unsafe { code(self.0.clone(), argument) }
    }

    /// What the closure `closure` captured.
    ///
    /// # Safety
    ///
    /// `closure` is a `Closure<A, R>` that `new` made with a `C`.
    #[must_use]
    pub unsafe fn captured<C>(closure: &Reference) -> &C {
        // SAFETY: the caller's contract above.
        let body: &Captured<A, R, C> = unsafe { closure.body() };

        &body.captured
    }
}

impl<A, R> Clone for Closure<A, R> {
    fn clone(&self) -> Self {
        Self(self.0.clone(), PhantomData)
    }
}

#[cfg(test)]
mod tests {
    use super::END;
    use super::Entries;
    use super::Key;
    use super::Keyed;

    #[test]
    fn keys_that_end_alike_stand_in_short_chains_in_the_order_they_were_added() {
        let keys: Vec<i64> = (0..4000).flat_map(|a| (0..40).map(move |b| a * 4096 + b)).collect();
        let mut table = Keyed::new(false);
        for &key in &keys {
            table.put(Key::Word(key), [0; 2]);
        }
        let entries = table.entries();
        let steps: usize = keys
            .iter()
            .map(|&key| {
                let (key, hash) = (Key::Word(key), Entries::hash(&Key::Word(key)));
                let mut place = entries.heads[entries.chain(hash)];
                let mut steps = 1;
                while !entries.listed[place as usize].is(hash, &key) {
                    place = entries.listed[place as usize].next;
                    assert_ne!(place, END);
                    steps += 1;
                }

                steps
            })
            .sum();
        assert!(steps <= keys.len() * 4, "{steps} steps to read {} keys", keys.len());
        assert!(table.iter().map(|(key, _)| if let Key::Word(word) = *key { word } else { -1 }).eq(keys));
    }
}
