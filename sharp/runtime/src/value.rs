//! The values compiled code and a Rust function pass each other.
//!
//! Each is one pointer to a counted object that starts with the header compiled code writes, so a call copies no text and
//! no list, and counts its holders as compiled code does. A function takes each as a holder of its own, and gives one back.

mod wide;

use std::any::Any;
use std::cell::Cell;
use std::cell::OnceCell;
use std::ffi::c_void;
use std::hash::BuildHasher;
use std::marker::PhantomData;
use std::mem::ManuallyDrop;
use std::mem::MaybeUninit;
use std::mem::offset_of;
use std::ops::Deref;
use std::ops::DerefMut;
use std::ops::Range;
use std::ptr::NonNull;
use std::sync::LazyLock;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

pub use wide::Wide;

use crate::any::boxed;
use crate::cycles;
use crate::cycles::Each;
use crate::cycles::Visit;
use crate::cycles::sharp_cycle_forget;
use crate::json::Described;
use crate::layout::Layout;
use crate::mixed::ARRAYS;
use crate::mixed::Mixed;
use crate::mixed::counted_slot;
use crate::parallel;
use crate::shared::SHARED;

/// The bit of the count of an object that is never freed. It is the first no count reaches: 268 million holders take
/// two gigabytes themselves, and an object that has more is never freed either.
const LASTING: u32 = 1 << 28;

/// The count compiled code gives an object that is never freed, as far as can be from where the bit would go.
const HELD_FOR_GOOD: u32 = LASTING | (LASTING >> 1);

/// The count of a text that lies in the room of a compiled function, as far as can be from another one's: what keeps
/// the text takes a copy.
const IN_ROOM: u32 = LASTING | (LASTING >> 2) | (LASTING >> 4) | (LASTING >> 5);

/// The bit of the count that says the collector holds the object as a root, so it is not kept twice. It counts no
/// holder. Compiled code leaves it out as it asks whether an object lost its last one.
const BUFFERED: u32 = 1 << 29;

/// The start of every object, as compiled code lays it out: one word, as an object is mostly a few of them.
#[repr(C, align(8))]
pub struct Header {
    pub(crate) holders: Cell<u32>,
    /// An object of [`Tables`] stands on the table that says how the collector sees it now.
    pub(crate) table: TableCell,
}

/// The table of an object, as how far it is from where the program lies in memory.
pub(crate) struct TableCell(Cell<u32>);

/// Where the program lies. An executable that links musl is not moved from the place the linker gave it, which the low
/// half of an address reaches.
#[cfg(target_env = "musl")]
const fn program() -> usize {
    0
}

/// As above, for one that the system puts anywhere.
#[cfg(not(target_env = "musl"))]
fn program() -> usize {
    unsafe extern "C" {
        #[cfg_attr(target_os = "macos", link_name = "_mh_execute_header")]
        safe static __executable_start: u8;
    }

    (&raw const __executable_start).expose_provenance()
}

impl TableCell {
    #[inline]
    pub(crate) fn new(table: &'static Table) -> Self {
        Self(Cell::new(Self::place(table)))
    }

    #[inline]
    fn place(table: &'static Table) -> u32 {
        (std::ptr::from_ref(table).expose_provenance() - program()) as u32
    }

    #[inline]
    pub(crate) fn get(&self) -> &'static Table {
        // SAFETY: the place is that of a table, which lives as long as the program.
        unsafe { &*std::ptr::with_exposed_provenance(program() + self.0.get() as usize) }
    }

    #[inline]
    pub(crate) fn set(&self, table: &'static Table) {
        self.0.set(Self::place(table));
    }
}

/// The address of the table of a live object.
///
/// # Safety
///
/// `object` is a live object.
pub(crate) unsafe fn table_of(object: *const c_void) -> usize {
    // SAFETY: the caller's contract above, and every object starts with its header.
    std::ptr::from_ref(unsafe { &*object.cast::<Header>() }.table.get()).addr()
}

impl Header {
    /// The header of an object that is never freed.
    pub(crate) fn lasting(table: &'static Table) -> Self {
        Self { holders: Cell::new(HELD_FOR_GOOD), table: TableCell::new(table) }
    }

    /// The count of holders as threads that share the object read and write it.
    fn counted(&self) -> &AtomicU32 {
        // SAFETY: a `Cell<u32>` is one aligned `u32`, and while threads share the object, each reads and writes it here.
        unsafe { AtomicU32::from_ptr(self.holders.as_ptr()) }
    }

    pub(crate) fn holders(&self) -> u32 {
        self.counted().load(Ordering::Relaxed) & !BUFFERED
    }

    /// Whether the collector holds the object as a root.
    pub(crate) fn buffered(&self) -> bool {
        self.counted().load(Ordering::Relaxed) & BUFFERED != 0
    }

    /// Says whether the collector holds the object as a root.
    pub(crate) fn buffer(&self, buffered: bool) {
        if parallel::running() {
            // Other threads count its holders now, so the bit alone changes.
            if buffered {
                self.counted().fetch_or(BUFFERED, Ordering::Relaxed);
            } else {
                self.counted().fetch_and(!BUFFERED, Ordering::Relaxed);
            }
            return;
        }
        let held = self.holders.get() & !BUFFERED;
        self.holders.set(if buffered { held | BUFFERED } else { held });
    }

    /// Counts `holders` more, or fewer, and gives how many there are then.
    fn count(&self, holders: i32) -> u32 {
        if parallel::running() {
            // A text the source writes and a case are never freed, so no thread writes their counts.
            let held = self.holders();
            if held & LASTING != 0 {
                return held;
            }
            let before = self.counted().fetch_add(holders.cast_unsigned(), Ordering::AcqRel);
            return before.wrapping_add_signed(holders) & !BUFFERED;
        }
        let counted = self.holders.get().wrapping_add_signed(holders);
        self.holders.set(counted);

        counted & !BUFFERED
    }
}

/// The first entries of an object's table, which free it and visit what it holds. A class's methods follow.
#[repr(C)]
pub(crate) struct Table {
    pub(crate) free: unsafe extern "C" fn(NonNull<Header>),
    /// None for an object that takes part in no cycle.
    pub(crate) visit: Option<Visit>,
    /// [`NUMBERED`] where each object holds its `Number` after its header, [`LEADS`] where one can lead to others that
    /// lead back to it, now or once it holds more, and [`HOLDS`] for a list that was made with its elements.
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

/// The bits of [`Table::numbered`].
const NUMBERED: usize = 1;
const LEADS: usize = 2;
/// Set where the memory of a list's object goes on past its body, with a place for elements.
const HOLDS: usize = 4;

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
                numbered: LEADS,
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

    /// The table of an object that leads to nothing yet, and stands on the other one once it does.
    const GREEN: &'static Table = &Table {
        free: Self::drop_box,
        visit: None,
        numbered: LEADS,
        json: None,
        keyed: None,
        value: 0,
        shared: Self::drop_box,
    };

    /// The tables of an object that holds more in its own memory after its body.
    const BESIDE: &'static Table =
        &Table { free: Self::free_beside, shared: Self::free_beside, numbered: HOLDS, ..*Self::TABLE };
    const BESIDE_GREEN: &'static Table =
        &Table { free: Self::drop_beside, shared: Self::drop_beside, numbered: LEADS | HOLDS, ..*Self::GREEN };

    unsafe extern "C" fn free_beside(object: NonNull<Header>) {
        if T::VISIT.is_some() {
            // SAFETY: the object is not freed yet.
            unsafe { sharp_cycle_forget(object) };
        }
        // SAFETY: the caller's contract.
        unsafe { Self::drop_beside(object) };
    }

    unsafe extern "C" fn drop_beside(object: NonNull<Header>) {
        // SAFETY: the last holder is gone, and the memory is read no more once the object is dropped.
        unsafe { std::ptr::drop_in_place(object.cast::<Self>().as_ptr()) };
        // SAFETY: the memory is a block of its own.
        let size = unsafe { crate::allocator::size_of_block(object.as_ptr().cast()) };
        // SAFETY: the alignment is a power of two, and the block was given with it.
        let layout = unsafe { std::alloc::Layout::from_size_align_unchecked(size, align_of::<Header>()) };
        // SAFETY: as above, and nothing holds the object any more.
        unsafe { std::alloc::dealloc(object.as_ptr().cast(), layout) };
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
        let header = Header { holders: Cell::new(1), table: TableCell::new(table) };

        Self(NonNull::from(Box::leak(Box::new(Object { header, body }))).cast())
    }

    /// A new object of the built-in class the table is of.
    pub(crate) fn built_in<T>(table: &'static Table, held: T) -> Self
    where
        T: 'static,
    {
        let header = Header { holders: Cell::new(1), table: TableCell::new(table) };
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
    pub(crate) fn let_go(self) -> u32 {
        let left = self.holders() - 1;
        let held = &self.header().holders;
        held.set(held.get() - 1);
        if left > 0 && self.header().table.get().visit.is_some() {
            // SAFETY: the object is live, and its table can visit what it holds.
            unsafe { cycles::root(self.0) };
        }
        std::mem::forget(self);

        left
    }

    fn armed(&self) -> bool {
        self.numbered().is_some_and(|number| number.flags.get() & ARMED != 0)
    }

    fn numbered(&self) -> Option<&Number> {
        // SAFETY: an object whose table says it is numbered holds its `Number` after its header.
        (self.header().table.get().numbered & NUMBERED != 0).then(|| unsafe { self.body::<Number>() })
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
    pub fn holders(&self) -> u32 {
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
            unsafe { self.part::<T>() };
        }
        // SAFETY: the caller's contract above, and no other holder reads the object.
        unsafe { &mut self.0.cast::<Object<T>>().as_mut().body }
    }

    /// Has this holder hold a copy of the object in its place.
    ///
    /// # Safety
    ///
    /// As for [`Self::own`].
    #[cold]
    #[inline(never)]
    unsafe fn part<T>(&mut self)
    where
        T: Body + Clone,
    {
        // SAFETY: the caller's contract above.
        let copy = Self::new(unsafe { self.body::<T>() }.clone());
        let table = self.header().table.get();
        copy.header().table.set(unrecorded(table).unwrap_or(table));
        // The old holder goes once the copy stands in its place, so the collector reads no freed one.
        drop(std::mem::replace(self, copy));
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

    /// Where the object lies.
    pub(crate) fn address(&self) -> i64 {
        self.0.as_ptr() as i64
    }

    /// Whether both are holders of one object.
    pub(crate) fn same(&self, other: &Self) -> bool {
        self.0 == other.0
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
            unsafe { cycles::root(self.0) };
        }
    }
}

/// What hashes a `string` key, seeded once for the process.
static TEXT_HASHER: LazyLock<foldhash::fast::RandomState> = LazyLock::new(foldhash::fast::RandomState::default);

/// The seed of the hash of a short `string`.
static TEXT_SEED: LazyLock<(u64, u64)> = LazyLock::new(|| (TEXT_HASHER.hash_one(1u8), TEXT_HASHER.hash_one(2u8)));

/// The bit of each byte of a word that no ASCII byte has.
const HIGH: u64 = u64::MAX / 255 * 0x80;

/// The longest text that keeps no hash.
const UNKEPT: usize = 2 * WORD;

/// The bytes of a word.
const WORD: usize = size_of::<u64>();

/// The word of the eight bytes, the first of them lowest.
#[expect(clippy::little_endian_bytes, reason = "the first byte is the lowest one on every processor")]
#[inline]
pub(crate) const fn word(bytes: [u8; WORD]) -> u64 {
    u64::from_le_bytes(bytes)
}

/// The eight bytes of [`word`].
#[expect(clippy::little_endian_bytes, reason = "as in `word`")]
#[inline]
pub(crate) const fn word_bytes(word: u64) -> [u8; WORD] {
    word.to_le_bytes()
}

/// The word of `bytes` at `from`, with 0 for each byte past the end. No read crosses from one word to the next, as a
/// processor waits for a write that a later read covers only a part of.
#[expect(clippy::little_endian_bytes, reason = "as in `word`")]
#[inline]
pub(crate) fn word_of(bytes: &[u8], from: usize) -> u64 {
    let rest = bytes.get(from..).unwrap_or_default();
    if let Some(whole) = rest.first_chunk() {
        return word(*whole);
    }
    let (mut word, mut at) = (0, 0);
    if let Some(part) = rest.first_chunk::<4>() {
        (word, at) = (u64::from(u32::from_le_bytes(*part)), 4);
    }
    if let Some(part) = rest.get(at..).and_then(<[u8]>::first_chunk::<2>) {
        (word, at) = (word | (u64::from(u16::from_le_bytes(*part)) << (8 * at)), at + 2);
    }

    rest.get(at).map_or(word, |&last| word | (u64::from(last) << (8 * at)))
}

/// Whether the two hold the same bytes, a few of them compared with no call.
#[inline]
pub(crate) fn are_same(one: &[u8], two: &[u8]) -> bool {
    if one.len() != two.len() {
        return false;
    }
    if one.len() <= WORD {
        return word_of(one, 0) == word_of(two, 0);
    }
    if one.len() > 2 * WORD {
        return one == two;
    }

    // The first and the last bytes, which may lie over each other.
    one.first_chunk::<WORD>() == two.first_chunk() && one.last_chunk::<WORD>() == two.last_chunk()
}

/// Copies the bytes to the room, a few of them with no call.
///
/// # Safety
///
/// `room` takes the bytes, and is none of them.
#[inline]
pub(crate) unsafe fn copy_to(room: *mut u8, bytes: &[u8]) {
    if bytes.len() > 32 {
        // SAFETY: the caller's contract above.
        unsafe { room.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) };
        return;
    }
    // The first and the last bytes, which may lie over each other.
    macro_rules! ends {
        ($length:literal) => {
            if let (Some(first), Some(last)) = (bytes.first_chunk::<$length>(), bytes.last_chunk::<$length>()) {
                // SAFETY: as above.
                unsafe { room.cast::<[u8; $length]>().write(*first) };
                // SAFETY: as above.
                let place = unsafe { room.add(bytes.len() - $length) };
                // SAFETY: as above.
                unsafe { place.cast::<[u8; $length]>().write(*last) };
                return;
            }
        };
    }
    ends!(16);
    ends!(8);
    ends!(4);
    ends!(2);
    if let Some(&only) = bytes.first() {
        // SAFETY: as above.
        unsafe { room.write(only) };
    }
}

/// The word the first bytes of `rest` are, `length` of them, with 0 for the others.
#[inline]
fn first_word(rest: &[u8; WORD], length: usize) -> u64 {
    word(*rest) & u64::MAX.unbounded_shr(64 - 8 * length as u32)
}

const UTF8_VALID: u64 = 1 << 55;
const UTF8_INVALID: u64 = 1 << 56;
const UTF8_CHECKED: u64 = UTF8_VALID | UTF8_INVALID;
/// Both marks, as no text has both: each of the bytes is ASCII, so its places are its characters'. Compiled code reads
/// them.
const ASCII: u64 = UTF8_CHECKED;

pub trait Chars {
    fn chars_bytes(&self) -> &[u8];

    fn utf8(&self) -> Option<&str> {
        std::str::from_utf8(self.chars_bytes()).ok()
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
        let Some(kept) = self.kept() else {
            if self.is_ascii() {
                // SAFETY: ASCII is UTF-8.
                return Some(unsafe { std::str::from_utf8_unchecked(self) });
            }
            return std::str::from_utf8(self).ok();
        };
        match self.checked(kept) {
            // SAFETY: the mark says so of these bytes, which never change.
            UTF8_VALID | ASCII => Some(unsafe { std::str::from_utf8_unchecked(self) }),
            _ => None,
        }
    }
}

/// A `string`: bytes in a buffer of its own, or a view into another's.
#[repr(transparent)]
#[derive(Clone, Debug)]
pub struct Text(Reference);

/// What every `string` object holds first.
#[derive(Debug)]
#[repr(C)]
struct Bytes {
    start: NonNull<u8>,
    length: usize,
}

/// What a `string` object holds first where its bytes are elsewhere. Compiled code writes a literal as one that no
/// holder ever frees.
#[repr(C)]
struct Hashed {
    bytes: Bytes,
    /// The hash the bytes have as a key, or 0 until one is asked for, as PHP's `zend_string` keeps it. Two of its bits
    /// say whether the bytes are UTF-8, once that was asked.
    hash: AtomicU64,
}

pub const STRING: Layout = Layout {
    name: "string",
    offsets: &[
        offset_of!(Object<Bytes>, header.holders),
        offset_of!(Object<Bytes>, header.table),
        offset_of!(Object<Hashed>, body.bytes.start),
        offset_of!(Object<Hashed>, body.bytes.length),
        offset_of!(Object<Hashed>, body.hash),
    ],
    size: Some(size_of::<Object<Hashed>>()),
};

pub const GROWN_STRING: Layout = Layout {
    name: "string with room",
    offsets: &[
        offset_of!(Object<Grown>, header.holders),
        offset_of!(Object<Grown>, header.table),
        offset_of!(Object<Grown>, body.held.bytes.start),
        offset_of!(Object<Grown>, body.held.bytes.length),
        offset_of!(Object<Grown>, body.held.hash),
        offset_of!(Object<Grown>, body.capacity),
    ],
    size: Some(size_of::<Object<Grown>>()),
};

/// A text whose bytes follow it in its own memory, up to a whole word. Its hash follows them where it keeps one.
/// Compiled code writes a literal of a few bytes as one.
#[unsafe(export_name = "sharp_inline_text")]
static INLINE: Table = text_table(free_inline);

/// A text whose bytes are a `Vec`'s, with room for more. Compiled code adds a character to one where it lies.
#[unsafe(export_name = "sharp_grown_text")]
static GROWN: Table = text_table(free_grown);

/// A text whose bytes are part of another's.
static VIEW: Table = text_table(free_view);

/// A text in its reader's own room, whose bytes are part of another's.
static CUT: Table = text_table(free_none);

unsafe extern "C" fn free_none(_: NonNull<Header>) {}

const fn text_table(free: unsafe extern "C" fn(NonNull<Header>)) -> Table {
    Table { free, visit: None, numbered: 0, json: None, keyed: None, value: 0, shared: free }
}

#[repr(C)]
struct Grown {
    held: Hashed,
    capacity: usize,
}

#[repr(C)]
struct View {
    held: Hashed,
    /// The text whose bytes these are, which no change reaches while this one holds it.
    of: Text,
}

unsafe extern "C" fn free_inline(object: NonNull<Header>) {
    // SAFETY: only an inline text has this free in its table, and its last holder is gone.
    let length = unsafe { object.cast::<Object<Bytes>>().as_ref() }.body.length;
    // SAFETY: `Text::inline` took the memory with the layout of this length.
    unsafe { std::alloc::dealloc(object.as_ptr().cast(), Text::inline_layout(length)) };
}

unsafe extern "C" fn free_grown(object: NonNull<Header>) {
    // SAFETY: only a grown text has this free in its table, and its last holder is gone.
    let object = unsafe { Box::from_raw(object.cast::<Object<Grown>>().as_ptr()) };
    let Grown { held: Hashed { bytes, .. }, capacity } = &object.body;
    // SAFETY: the parts are a `Vec`'s.
    drop(unsafe { Vec::from_raw_parts(bytes.start.as_ptr(), bytes.length, *capacity) });
}

unsafe extern "C" fn free_view(object: NonNull<Header>) {
    // SAFETY: only a view has this free in its table, and its last holder is gone.
    drop(unsafe { Box::from_raw(object.cast::<Object<View>>().as_ptr()) });
}

/// The text of each byte, once code reads it.
type Bytewise = [OnceCell<Text>; 256];

thread_local! {
    /// Those of the thread. One that reads none takes no memory for them. The pointer alone is quicker to read than what
    /// frees them as the thread ends.
    static BYTES: Cell<Option<NonNull<Bytewise>>> = const { Cell::new(None) };
    static OF_THREAD: Cell<Option<Freed>> = const { Cell::new(None) };
}

/// Frees the thread's texts of each byte.
struct Freed(NonNull<Bytewise>);

impl Drop for Freed {
    fn drop(&mut self) {
        BYTES.set(None);
        // SAFETY: `make_bytes` made the box, and no code of the thread finds it from here on.
        drop(unsafe { Box::from_raw(self.0.as_ptr()) });
    }
}

#[cold]
fn make_bytes() -> NonNull<Bytewise> {
    let made = NonNull::from(Box::leak(Box::new([const { OnceCell::new() }; 256])));
    BYTES.set(Some(made));
    // A thread that is ending already keeps them.
    let _ = OF_THREAD.try_with(|held| held.set(Some(Freed(made))));

    made
}

/// What `read` makes of the thread's texts of each byte.
#[inline]
fn with_bytes<T>(read: impl FnOnce(&Bytewise) -> T) -> T {
    let made = BYTES.get().unwrap_or_else(make_bytes);

    // SAFETY: the box lasts until the thread ends, and `read` runs before that.
    read(unsafe { made.as_ref() })
}

/// A text at most this long is copied where it could have kept the bytes it is made of.
const COPIED: usize = 256;

/// A view of at most this many bytes is a copy, which takes no more memory than a view does.
const VIEWED: usize = 24;

impl Text {
    #[must_use]
    pub fn new(bytes: Vec<u8>) -> Self {
        if bytes.len() <= COPIED {
            return Self::copied(&bytes);
        }
        let mut bytes = bytes;
        bytes.shrink_to_fit();

        Self::grown(bytes)
    }

    /// A text of its own copy of `bytes`, which are one word or two at most and not none.
    fn short(bytes: &[u8]) -> Self {
        let next = if bytes.len() > WORD { word_of(bytes, WORD) } else { 0 };

        Self::of_words((word_of(bytes, 0), next), bytes.len())
    }

    /// The text of the first `length` bytes of these words, at least one, whose others are 0.
    #[inline]
    fn of_words((first, next): (u64, u64), length: usize) -> Self {
        assert!((1..=UNKEPT).contains(&length), "a text of one word or two");
        let write = |room: *mut u8| {
            let room = room.cast::<[u8; WORD]>();
            // SAFETY: the room has a whole word for the first bytes.
            unsafe { room.write(word_bytes(first)) };
            if length > WORD {
                // SAFETY: as above, and one for the bytes after them.
                let last = unsafe { room.add(1) };
                // SAFETY: as above.
                unsafe { last.write(word_bytes(next)) };
            }
        };

        // SAFETY: the words hold each of the bytes.
        unsafe { Self::inline(length, write) }
    }

    /// A text of its own copy of `bytes`.
    #[must_use]
    #[inline]
    pub fn copied(bytes: &[u8]) -> Self {
        if (1..=UNKEPT).contains(&bytes.len()) {
            return Self::short(bytes);
        }
        let copy = |room: *mut u8| {
            if bytes.len() > 32 {
                // SAFETY: the room takes the bytes.
                return unsafe { room.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) };
            }
            for from in (0..bytes.len()).step_by(WORD) {
                // SAFETY: the room goes on to a whole word.
                let at = unsafe { room.add(from) };
                // SAFETY: as above.
                unsafe { at.cast::<[u8; WORD]>().write(word_bytes(word_of(bytes, from))) };
            }
        };

        // SAFETY: the copy writes each of the bytes.
        unsafe { Self::inline(bytes.len(), copy) }
    }

    /// The text itself, or a copy of a short one that has room for more.
    pub(crate) fn fitted(&self) -> Self {
        let is_grown = std::ptr::eq(self.0.header().table.get(), &raw const GROWN);

        if is_grown && self.len() <= COPIED { Self::copied(self) } else { self.clone() }
    }

    /// A text of the first `length` bytes of `rest`. More bytes mostly follow them, so a short one is read as a word.
    #[inline]
    pub(crate) fn cut(rest: &[u8], length: usize) -> Self {
        match rest.first_chunk() {
            Some(first) if (1..=WORD).contains(&length) => {
                let word = first_word(first, length);
                // SAFETY: the room goes on to the end of the word.
                let write = |room: *mut u8| unsafe { room.cast::<[u8; WORD]>().write(word_bytes(word)) };

                // SAFETY: the word holds each of the bytes.
                unsafe { Self::inline(length, write) }
            }
            _ => Self::copied(&rest[..length]),
        }
    }

    /// This text with the first `length` bytes of `rest` in place of its own, where only the caller holds it, and both
    /// are so short that it keeps nothing but them. None where it can't.
    #[inline]
    pub(crate) fn again(&self, rest: &[u8], length: usize) -> Option<Self> {
        let room = self.len().next_multiple_of(WORD);
        let is_short = (1..=UNKEPT).contains(&self.len()) && (1..=room).contains(&length);
        if !is_short || self.holders() != 1 || !std::ptr::eq(self.0.header().table.get(), &raw const INLINE) {
            return None;
        }
        let bytes = &rest[..length];
        let start = self.bytes().start.cast::<u64>();
        let first = match rest.first_chunk() {
            Some(first) if length <= WORD => first_word(first, length),
            _ => word_of(bytes, 0),
        };
        // SAFETY: an inline text starts where a word does, and only the caller reads it.
        unsafe { start.write(first) };
        if room > WORD {
            // SAFETY: as above, and it has room for a second one.
            let next = unsafe { start.add(1) };
            // SAFETY: as above.
            unsafe { next.write(word_of(bytes, WORD)) };
        }
        // SAFETY: a `Text` refers to an object whose body starts with `Bytes`.
        let held = unsafe { &raw mut (*self.0.0.cast::<Object<Bytes>>().as_ptr()).body.length };
        // SAFETY: as above, and only the caller reads it.
        unsafe { held.write(length) };

        Some(self.clone())
    }

    /// A text of the byte, `length` times.
    pub(crate) fn filled(byte: u8, length: usize) -> Self {
        // SAFETY: the room takes the bytes.
        let write = |room: *mut u8| unsafe { room.write_bytes(byte, length) };

        // SAFETY: each of the bytes is written.
        unsafe { Self::inline(length, write) }
    }

    /// A text of each byte changed by `change`.
    #[must_use]
    pub fn changed(bytes: &[u8], mut change: impl FnMut(&u8) -> u8) -> Self {
        let write = |room: *mut u8| {
            // SAFETY: the room takes the bytes, and no byte needs a drop, so it can hold any.
            let room = unsafe { std::slice::from_raw_parts_mut(room.cast::<MaybeUninit<u8>>(), bytes.len()) };
            for (place, byte) in room.iter_mut().zip(bytes) {
                place.write(change(byte));
            }
        };

        // SAFETY: the change writes each of the bytes.
        unsafe { Self::inline(bytes.len(), write) }
    }

    /// The text with each letter in upper or lower case, where it is ASCII. One of at most two words is changed a word at
    /// a time.
    pub(crate) fn cased(&self, upper: bool) -> Option<Self> {
        const EACH: u64 = HIGH >> 7;
        if !self.is_ascii() {
            return None;
        }
        let first = if upper { b'a' } else { b'A' };
        if !(1..=UNKEPT).contains(&self.len()) {
            return Some(Self::changed(self, |byte| byte ^ (u8::from(byte.wrapping_sub(first) < 26) << 5)));
        }
        let change = |word: u64| {
            // No byte is above 127, so none of these sums reaches the next one. The high bit says each letter.
            let from = word + EACH * u64::from(0x80 - first);
            let past = word + EACH * u64::from(0x80 - first - 26);

            word ^ (((from & !past) & HIGH) >> 2)
        };
        let (one, two) = self.words();
        let write = |room: *mut u8| {
            let room = room.cast::<[u8; WORD]>();
            // SAFETY: the room goes on to the end of the last word.
            unsafe { room.write(word_bytes(change(one))) };
            if self.len() > WORD {
                // SAFETY: as above.
                let next = unsafe { room.add(1) };
                // SAFETY: as above.
                unsafe { next.write(word_bytes(change(two))) };
            }
        };

        // SAFETY: the words hold each of the bytes.
        Some(unsafe { Self::inline(self.len(), write) })
    }

    /// A text of the parts, one after another.
    #[must_use]
    pub fn of_parts<'part>(parts: impl Iterator<Item = &'part [u8]> + Clone) -> Self {
        let length = parts.clone().map(<[u8]>::len).sum();
        let write = |mut room: *mut u8| {
            for part in parts {
                // SAFETY: the parts are as long together as the text.
                unsafe { copy_to(room, part) };
                // SAFETY: as above.
                room = unsafe { room.add(part.len()) };
            }
        };

        // SAFETY: the parts are each of the bytes.
        unsafe { Self::inline(length, write) }
    }

    /// The memory of a text of this length, whose bytes fill whole words, and of its hash where it keeps one.
    fn inline_layout(length: usize) -> std::alloc::Layout {
        let room = length.next_multiple_of(WORD) + if length > UNKEPT { WORD } else { 0 };
        // SAFETY: the alignment is a power of two, and no text is as long as half the address space.
        unsafe {
            std::alloc::Layout::from_size_align_unchecked(size_of::<Object<Bytes>>() + room, align_of::<Header>())
        }
    }

    /// A text of `length` bytes that `write` writes.
    ///
    /// # Safety
    ///
    /// `write` writes each of the bytes from the pointer it gets.
    #[inline]
    pub(crate) unsafe fn inline(length: usize, write: impl FnOnce(*mut u8)) -> Self {
        let layout = Self::inline_layout(length);
        // SAFETY: the layout holds the header at least.
        let Some(object) = NonNull::new(unsafe { std::alloc::alloc(layout) }) else {
            std::alloc::handle_alloc_error(layout);
        };
        // SAFETY: the memory goes on for `length` bytes from here.
        let start = unsafe { object.add(size_of::<Object<Bytes>>()) };
        let words = start.cast::<u64>();
        if !length.is_multiple_of(WORD) {
            // The bytes past the end are 0, so a key is hashed and compared by whole words.
            // SAFETY: the memory goes on to the end of the word the last byte is in.
            let last = unsafe { words.add(length / WORD) };
            // SAFETY: as above.
            unsafe { last.write(0) };
        }
        if length > UNKEPT {
            // SAFETY: the word after the bytes is the hash's.
            let hash = unsafe { words.add(length.div_ceil(WORD)) };
            // SAFETY: as above.
            unsafe { hash.write(0) };
        }
        write(start.as_ptr());
        let header = Header { holders: Cell::new(1), table: TableCell::new(&INLINE) };
        let object = object.cast::<Object<Bytes>>();
        // SAFETY: the memory is the object's, and nothing else names it.
        unsafe { object.write(Object { header, body: Bytes { start, length } }) };

        Self(Reference(object.cast()))
    }

    /// A text of the bytes, which keeps the room they have.
    fn grown(bytes: Vec<u8>) -> Self {
        let mut bytes = ManuallyDrop::new(bytes);
        let (length, capacity) = (bytes.len(), bytes.capacity());
        // SAFETY: a `Vec`'s pointer is never null.
        let start = unsafe { NonNull::new_unchecked(bytes.as_mut_ptr()) };
        let header = Header { holders: Cell::new(1), table: TableCell::new(&GROWN) };
        let body = Grown { held: Hashed { bytes: Bytes { start, length }, hash: AtomicU64::new(0) }, capacity };

        Self(Reference(NonNull::from(Box::leak(Box::new(Object { header, body }))).cast()))
    }

    /// Adds a text of at most four words where this one has room for two words or for four and no other holder, and
    /// gives whether it did.
    #[inline(always)]
    fn add_short(&mut self, part: &Self) -> bool {
        const FOUR: usize = 4 * WORD;
        let Some(grown) = self.with_room(part.len().max(1).next_multiple_of(UNKEPT)) else {
            return false;
        };
        if part.len() > UNKEPT {
            let bytes = &mut grown.held.bytes;
            let (Some(first), Some(last)) = (part.first_chunk::<UNKEPT>(), part.last_chunk::<UNKEPT>()) else {
                return false;
            };
            if part.len() > FOUR || std::ptr::eq(bytes.start.as_ptr(), part.as_ptr()) {
                return false;
            }
            // SAFETY: the buffer has room for four words past the last byte, which is more than the part has.
            let end = unsafe { bytes.start.add(bytes.length) };
            // SAFETY: as above.
            unsafe { end.cast::<[u8; UNKEPT]>().write(*first) };
            // SAFETY: as above. The last bytes may lie over the first ones, which are the same there.
            let place = unsafe { end.add(part.len() - UNKEPT) };
            // SAFETY: as above.
            unsafe { place.cast::<[u8; UNKEPT]>().write(*last) };
            bytes.length += part.len();
            let is_ascii = first.iter().chain(last).all(u8::is_ascii);
            grown.held.hash = AtomicU64::new(if is_ascii { Self::of_longer(&grown.held.hash) } else { 0 });

            return true;
        }
        let bytes = &mut grown.held.bytes;
        // SAFETY: the buffer has room for two words past the last byte.
        let end = unsafe { bytes.start.add(bytes.length) };
        let (first, last) = part.words();
        // SAFETY: as above.
        unsafe { end.cast::<[[u8; WORD]; 2]>().write([word_bytes(first), word_bytes(last)]) };
        bytes.length += part.len();
        let is_ascii = (first | last) & HIGH == 0;
        grown.held.hash = AtomicU64::new(if is_ascii { Self::of_longer(&grown.held.hash) } else { 0 });

        true
    }

    /// Adds bytes that are ASCII and that another text holds.
    #[inline]
    fn add_ascii(&mut self, part: &[u8]) {
        if let Some(grown) = self.with_room(part.len()) {
            let bytes = &mut grown.held.bytes;
            // SAFETY: the buffer has room for the part past the last byte.
            let end = unsafe { bytes.start.add(bytes.length) };
            // SAFETY: as above.
            unsafe { copy_to(end.as_ptr(), part) };
            bytes.length += part.len();
            grown.held.hash = AtomicU64::new(Self::of_longer(&grown.held.hash));
            return;
        }
        // SAFETY: the room takes the bytes.
        let write = |room: *mut u8| unsafe { copy_to(room, part) };
        // SAFETY: the copy writes each of the bytes.
        unsafe { self.append_where_none(part.len(), write) };
    }

    /// What the text holds, where it grew, has room for `more` bytes, and no other holder.
    #[inline]
    fn with_room(&mut self, more: usize) -> Option<&mut Grown> {
        if !std::ptr::eq(self.0.header().table.get(), &raw const GROWN) || self.holders() != 1 {
            return None;
        }
        // SAFETY: a grown text's object holds a `Grown`, and this is its only holder.
        let grown = unsafe { &mut self.0.0.cast::<Object<Grown>>().as_mut().body };

        (grown.capacity - grown.held.bytes.length >= more).then_some(grown)
    }

    /// What a text keeps once ASCII bytes are added to it, which had `kept`: the mark that says each byte is, so that no
    /// text is searched again each time a little is added to it.
    #[inline]
    fn of_longer(kept: &AtomicU64) -> u64 {
        if kept.load(Ordering::Relaxed) & UTF8_CHECKED == ASCII { ASCII } else { 0 }
    }

    /// Adds the first `length` bytes of the word, as [`Self::add_short`] does.
    #[inline]
    fn add_word(&mut self, word: impl FnOnce() -> u64, length: usize) -> bool {
        let Some(grown) = self.with_room(WORD) else {
            return false;
        };
        let bytes = &mut grown.held.bytes;
        // SAFETY: the buffer has room for a word past the last byte.
        let end = unsafe { bytes.start.add(bytes.length) };
        let word = word();
        // SAFETY: as above.
        unsafe { end.cast::<[u8; WORD]>().write(word_bytes(word)) };
        bytes.length += length;
        let is_ascii = word & HIGH.checked_shr(8 * (WORD - length) as u32).unwrap_or(0) == 0;
        grown.held.hash = AtomicU64::new(if is_ascii { Self::of_longer(&grown.held.hash) } else { 0 });

        true
    }

    /// Adds the first `length` bytes of the word at the end, at most 8.
    pub(crate) fn push_word(&mut self, word: u64, length: usize) {
        if !self.add_word(|| word, length) {
            let bytes = &word_bytes(word)[..length];
            // SAFETY: the room takes the bytes.
            let write = |room: *mut u8| unsafe { copy_to(room, bytes) };
            // SAFETY: the copy writes each of the bytes.
            unsafe { self.append(length, write) };
        }
    }

    /// Adds the byte to a short text of no other holder whose last word has room for it, and gives whether it did.
    #[inline]
    pub(crate) fn takes_byte(&mut self, byte: u8) -> bool {
        let length = self.len();
        if length.is_multiple_of(WORD)
            || length >= UNKEPT
            || self.holders() != 1
            || !std::ptr::eq(self.0.header().table.get(), &raw const INLINE)
        {
            return false;
        }
        // SAFETY: the text has its own bytes, and no other holder.
        let bytes = unsafe { &mut self.0.0.cast::<Object<Bytes>>().as_mut().body };
        // SAFETY: the last word is in the text's memory, and its bytes past the end are 0.
        let end = unsafe { bytes.start.add(length) };
        // SAFETY: as above.
        unsafe { end.write(byte) };
        bytes.length = length + 1;

        true
    }

    /// Whether a short text of no other holder takes the same memory with this many bytes.
    #[inline]
    fn has_room_to(&self, length: usize) -> bool {
        length <= UNKEPT
            && length <= self.len().next_multiple_of(WORD)
            && self.holders() == 1
            && std::ptr::eq(self.0.header().table.get(), &raw const INLINE)
    }

    /// Adds the bytes `write` writes at the end, `more` in number. No other holder sees the change.
    ///
    /// # Safety
    ///
    /// `write` writes each of the bytes from the pointer it gets.
    #[inline]
    unsafe fn append(&mut self, more: usize, write: impl FnOnce(*mut u8)) {
        let Some(grown) = self.with_room(more) else {
            // SAFETY: the caller's contract above.
            return unsafe { self.append_where_none(more, write) };
        };
        let bytes = &mut grown.held.bytes;
        // SAFETY: the buffer has room for `more` bytes past the last one.
        let end = unsafe { bytes.start.add(bytes.length) }.as_ptr();
        write(end);
        bytes.length += more;
        // SAFETY: `write` wrote each of the bytes.
        let is_ascii =
            Self::of_longer(&grown.held.hash) == ASCII && unsafe { std::slice::from_raw_parts(end, more) }.is_ascii();
        grown.held.hash = AtomicU64::new(if is_ascii { ASCII } else { 0 });
    }

    /// As [`Self::append`], for a text that has another holder, or no room for the bytes.
    ///
    /// # Safety
    ///
    /// As there.
    #[inline(never)]
    unsafe fn append_where_none(&mut self, more: usize, write: impl FnOnce(*mut u8)) {
        let length = self.len() + more;
        let known = self.kept().map_or(0, Self::of_longer);
        if !std::ptr::eq(self.0.header().table.get(), &raw const GROWN) || self.holders() != 1 {
            if self.has_room_to(length) {
                // SAFETY: the text has its own bytes, and room for the rest.
                let object = unsafe { self.0.0.cast::<Object<Bytes>>().as_mut() };
                // SAFETY: as above.
                write(unsafe { object.body.start.add(object.body.length) }.as_ptr());
                object.body.length = length;
                return;
            }
            // More goes to a text that something was added to before, so that one gets room for it.
            if length <= VIEWED && self.len() <= UNKEPT {
                let held: &[u8] = self;
                let both = |room: *mut u8| {
                    for from in (0..held.len()).step_by(WORD) {
                        // SAFETY: the room takes the held bytes and goes on to a whole word.
                        let at = unsafe { room.add(from) };
                        // SAFETY: as above.
                        unsafe { at.cast::<[u8; WORD]>().write(word_bytes(word_of(held, from))) };
                    }
                    // SAFETY: as above.
                    write(unsafe { room.add(held.len()) });
                };
                // SAFETY: the held bytes are written first, and `write` writes the rest.
                let longer = unsafe { Self::inline(length, both) };
                *self = longer;
                return;
            }
            let mut bytes = Vec::with_capacity(length.max(self.len() * 2));
            bytes.extend_from_slice(self);
            *self = Self::grown(bytes);
        }
        // SAFETY: a grown text's object holds a `Grown`, and this is its only holder.
        let grown = unsafe { &mut self.0.0.cast::<Object<Grown>>().as_mut().body };
        let bytes = &mut grown.held.bytes;
        let start = bytes.start.as_ptr();
        // SAFETY: the parts are a `Vec`'s, which go back into the object below.
        let mut buffer = ManuallyDrop::new(unsafe { Vec::from_raw_parts(start, bytes.length, grown.capacity) });
        buffer.reserve(more);
        // SAFETY: the room for `more` bytes begins past the last one.
        let added = unsafe { buffer.as_mut_ptr().add(buffer.len()) };
        write(added);
        // SAFETY: `write` wrote each of the bytes.
        let is_ascii = known == ASCII && unsafe { std::slice::from_raw_parts(added, more) }.is_ascii();
        // SAFETY: a `Vec`'s pointer is never null.
        bytes.start = unsafe { NonNull::new_unchecked(buffer.as_mut_ptr()) };
        bytes.length = length;
        grown.held.hash = AtomicU64::new(if is_ascii { ASCII } else { 0 });
        grown.capacity = buffer.capacity();
    }

    /// What `wrap` makes of the text of each byte, which each thread makes once and then shares, as PHP interns its
    /// `ZSTR_CHAR`.
    pub(crate) fn of_each_byte<T>(bytes: impl Iterator<Item = u8>, wrap: impl Fn(Self) -> T) -> Vec<T> {
        // The thread's table is found once for them all.
        with_bytes(|made| {
            bytes.map(|byte| wrap(made[usize::from(byte)].get_or_init(|| Self::copied(&[byte])).clone())).collect()
        })
    }

    /// The text of each byte, one after another.
    pub(crate) fn list_of_bytes(bytes: &[u8]) -> List<Self> {
        with_bytes(|made| {
            let texts = bytes.iter().map(|&byte| made[usize::from(byte)].get_or_init(|| Self::copied(&[byte])).clone());

            List::beside(bytes.len(), texts)
        })
    }

    /// The one text the thread has for the byte.
    #[inline]
    pub(crate) fn of_byte(byte: u8) -> Self {
        with_bytes(|made| made[usize::from(byte)].get_or_init(|| Self::copied(&[byte])).clone())
    }

    /// The bytes of `range`, which share this text's buffer.
    ///
    /// # Panics
    ///
    /// When `range` is not inside the text.
    #[must_use]
    pub fn view(&self, range: Range<usize>) -> Self {
        let part = &self[range];
        if part.len() <= VIEWED {
            return Self::copied(part);
        }
        let of = if std::ptr::eq(self.0.header().table.get(), &raw const VIEW) {
            // SAFETY: a view's object holds a `View`.
            unsafe { self.0.body::<View>() }.of.clone()
        } else {
            self.clone()
        };
        let header = Header { holders: Cell::new(1), table: TableCell::new(&VIEW) };
        let bytes = Bytes { start: NonNull::from(part).cast(), length: part.len() };
        // A part of an ASCII text is one too.
        let known = self.kept().map_or(0, |kept| kept.load(Ordering::Relaxed) & UTF8_CHECKED);
        let hash = AtomicU64::new(if known == ASCII { ASCII } else { 0 });
        let object = Object { header, body: View { held: Hashed { bytes, hash }, of } };

        Self(Reference(NonNull::from(Box::leak(Box::new(object))).cast()))
    }

    /// The text of `part`, some of this one's bytes: this text itself where it is all of them, its own bytes where it
    /// is most of them, and a copy where it would keep many more alive than it is. A part of a short text that grew is a
    /// copy too, so the loop that grew it has its room for the next one.
    pub(crate) fn part(&self, part: &[u8]) -> Self {
        if part.len() == self.len() {
            return self.kept_alive();
        }
        let from = (part.as_ptr() as usize).wrapping_sub(self.as_ptr() as usize);
        let inside = from.checked_add(part.len()).is_some_and(|end| end <= self.len());
        if let [byte] = part {
            return Self::of_byte(*byte);
        }
        let grew = self.len() <= COPIED && std::ptr::eq(self.0.header().table.get(), &raw const GROWN);
        if inside && !grew && part.len() >= self.len() / 2 && !self.is_in_room() {
            self.view(from..from + part.len())
        } else {
            Self::copied(part)
        }
    }

    /// Whether the text lies in the room of a compiled function, which writes another one there at any time.
    #[inline]
    fn is_in_room(&self) -> bool {
        const NEAR: u32 = LASTING >> 4;

        self.holders() / NEAR == IN_ROOM / NEAR
    }

    /// Another holder of the text, or a copy of one that lies in the room of a compiled function.
    #[inline]
    pub(crate) fn kept_alive(&self) -> Self {
        if self.is_in_room() { Self::copied(self) } else { self.clone() }
    }

    /// The hash of the bytes as a key, worked out once for a text of more than two words.
    #[inline]
    pub(crate) fn key_hash(&self) -> u64 {
        let Some(kept) = self.kept() else {
            return Self::short_hash(self.words(), self.len());
        };
        let hash = kept.load(Ordering::Relaxed) & !UTF8_CHECKED;
        if hash != 0 {
            return hash;
        }
        let hash = TEXT_HASHER.hash_one(&**self) & !UTF8_CHECKED;
        // A plain write, as one that keeps a mark another thread sets now takes twenty times as long. The mark is then
        // worked out again.
        kept.store((kept.load(Ordering::Relaxed) & UTF8_CHECKED) | hash, Ordering::Relaxed);

        hash
    }

    /// The hash of a text of these two words.
    #[inline]
    fn short_hash((first, last): (u64, u64), length: usize) -> u64 {
        let seed: &(u64, u64) = &TEXT_SEED;
        let mixed = u128::from(first ^ seed.0) * u128::from(last ^ seed.1 ^ ((length as u64) << 56));

        ((mixed as u64) ^ (mixed >> 64) as u64) & !UTF8_CHECKED
    }

    /// Whether each byte is ASCII, which a text of more than two words is searched for once.
    #[inline(always)]
    pub(crate) fn is_ascii(&self) -> bool {
        let Some(kept) = self.kept() else {
            let (first, last) = self.words();

            return (first | last) & HIGH == 0;
        };

        self.checked(kept) == ASCII
    }

    /// What the bytes are, [`UTF8_VALID`], [`UTF8_INVALID`] or [`ASCII`], which is looked for once.
    #[inline]
    fn checked(&self, kept: &AtomicU64) -> u64 {
        let word = kept.load(Ordering::Relaxed);

        if word & UTF8_CHECKED != 0 { word & UTF8_CHECKED } else { self.check(kept) }
    }

    #[cold]
    #[inline(never)]
    fn check(&self, kept: &AtomicU64) -> u64 {
        let found = match &**self {
            bytes if bytes.is_ascii() => ASCII,
            bytes if std::str::from_utf8(bytes).is_ok() => UTF8_VALID,
            _ => UTF8_INVALID,
        };
        // A plain write, as the one of the hash.
        kept.store(kept.load(Ordering::Relaxed) | found, Ordering::Relaxed);

        found
    }

    /// Where the text keeps its hash and whether it is UTF-8. A short one keeps neither, as both take no longer to work
    /// out than to read.
    #[inline]
    fn kept(&self) -> Option<&AtomicU64> {
        let bytes = self.bytes();
        if bytes.length <= UNKEPT {
            return None;
        }
        if std::ptr::eq(self.0.header().table.get(), &raw const INLINE) {
            // SAFETY: the word after the bytes of an inline text of this length is its hash's.
            let hash = unsafe { bytes.start.add(bytes.length.next_multiple_of(WORD)) };
            // SAFETY: as above, and it lies as long as the text does.
            return Some(unsafe { hash.cast::<AtomicU64>().as_ref() });
        }

        // SAFETY: any other text's object starts with a `Hashed`.
        Some(&unsafe { self.0.body::<Hashed>() }.hash)
    }

    /// The first two words of a text of at most two, with 0 for each byte past its end.
    #[inline]
    fn words(&self) -> (u64, u64) {
        let bytes: &[u8] = self;
        if !std::ptr::eq(self.0.header().table.get(), &raw const INLINE) {
            return (word_of(bytes, 0), word_of(bytes, WORD));
        }
        let start = self.bytes().start.cast::<u64>();
        // SAFETY: an inline text starts where a word does, and its memory goes on to the end of the last one.
        let first = || unsafe { start.read() };
        // SAFETY: as above, for the text of two words that asks it.
        let next = || unsafe { start.add(1) };

        match bytes.len() {
            0 => (0, 0),
            1..=WORD => (first(), 0),
            // SAFETY: as above.
            _ => (first(), unsafe { next().read() }),
        }
    }

    /// Whether these are the text's words, where it has as many bytes as the text they were read from.
    #[inline(always)]
    fn is_of(&self, (first, last): (u64, u64)) -> bool {
        if !std::ptr::eq(self.0.header().table.get(), &raw const INLINE) {
            return self.words() == (first, last);
        }
        if self.is_empty() {
            return true;
        }
        let start = self.bytes().start.cast::<u64>();
        // SAFETY: an inline text of a byte or more starts where a word does, and its memory goes on to the end of its
        // last word.
        let is_first = unsafe { start.read() } == first;
        if !is_first || self.len() <= WORD {
            return is_first;
        }
        // SAFETY: as above, for a text of two words.
        let next = unsafe { start.add(1) };

        // SAFETY: as above.
        unsafe { next.read() == last }
    }

    /// The first word of the text with 0 for each byte past its end, whose number says how it is ordered.
    #[inline]
    fn start_word(&self) -> u64 {
        let bytes: &[u8] = self;
        if bytes.len() <= WORD && std::ptr::eq(self.0.header().table.get(), &raw const INLINE) {
            return self.words().0.swap_bytes();
        }

        word_of(bytes, 0).swap_bytes()
    }

    /// Where the part first starts in the text.
    #[inline]
    pub(crate) fn find(&self, part: &Self) -> Option<usize> {
        #[cfg(target_arch = "x86_64")]
        if self.len() <= UNKEPT && (2..=WORD.min(self.len())).contains(&part.len()) {
            return crate::string::find_in_words(self.words(), self.len(), part.words().0, part.len());
        }

        crate::string::find(self, part)
    }

    /// Whether the two are the same bytes, which mostly short keys are asked.
    #[inline]
    fn same(&self, other: &Self) -> bool {
        self.len() == other.len()
            && if self.len() <= UNKEPT { self.words() == other.words() } else { **self == **other }
    }

    /// How many hold the text.
    #[must_use]
    pub fn holders(&self) -> u32 {
        self.0.holders()
    }

    fn bytes(&self) -> &Bytes {
        // SAFETY: a `Text` refers to an object whose body starts with `Bytes`.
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

/// The parts of a `string` that compiled code joins: texts and `int`s, each one word.
struct Parts<'parts> {
    words: &'parts [u64],
    /// The bit of each part that is an `int`.
    ints: u64,
}

impl Parts<'_> {
    /// The text of the parts, where it is one of two words at most and each `int` among them has few digits. The words
    /// of the parts go into its own one after another, so nothing is written twice.
    #[inline]
    fn short(&self) -> Option<Text> {
        let (mut held, mut length, mut ints) = (0u128, 0, self.ints);
        for word in self.words {
            let is_int = ints & 1 == 1;
            ints >>= 1;
            let (added, more) = if is_int {
                digits(word.cast_signed())?
            } else {
                // SAFETY: the word is a text's, which is one pointer that is never null.
                let text = unsafe { &*std::ptr::from_ref(word).cast::<Text>() };
                if text.len() > UNKEPT {
                    return None;
                }
                let (first, next) = text.words();

                (u128::from(first) | (u128::from(next) << 64), text.len())
            };
            if length + more > UNKEPT {
                return None;
            }
            // No part of a byte follows one that ends the last word.
            held |= if length == 0 { added } else { added << (length * 8 % 128) };
            length += more;
        }

        (length > 0).then(|| Text::of_words((held as u64, (held >> 64) as u64), length))
    }

    /// Calls `each` with every part, as a text or as an `int`.
    #[inline]
    fn each(&self, mut each: impl FnMut(Result<&Text, i64>)) {
        let mut ints = self.ints;
        for word in self.words {
            let is_int = ints & 1 == 1;
            // A part past the last bit is a text.
            ints >>= 1;
            if is_int {
                each(Err(word.cast_signed()));
            } else {
                // SAFETY: the word is a text's, which is one pointer that is never null.
                each(Ok(unsafe { &*std::ptr::from_ref(word).cast::<Text>() }));
            }
        }
    }

    fn length(&self) -> usize {
        let mut length = 0;
        self.each(|part| length += part.map_or_else(decimal_length, |text| text.len()));

        length
    }

    /// Writes them one after another.
    ///
    /// # Safety
    ///
    /// `room` takes `length` bytes.
    unsafe fn write(&self, mut room: *mut u8) {
        self.each(|part| match part {
            Ok(text) => {
                // SAFETY: the caller's contract above.
                unsafe { copy_to(room, text) };
                // SAFETY: as above.
                room = unsafe { room.add(text.len()) };
            }
            Err(value) => {
                let length = if let Some((digits, length)) = few_digits(value) {
                    // SAFETY: as above.
                    unsafe { copy_to(room, &word_bytes(digits)[..length]) };
                    length
                } else {
                    let length = decimal_length(value);
                    // SAFETY: as above.
                    unsafe { write_decimal(value, room, length) };
                    length
                };
                // SAFETY: as above.
                room = unsafe { room.add(length) };
            }
        });
    }
}

/// A number in decimal that takes sixteen bytes at most, with the first byte lowest, and how many they are.
#[inline(always)]
fn digits(value: i64) -> Option<(u128, usize)> {
    let size = value.unsigned_abs();
    let (digits, count) = if let Some((digits, count)) = few_digits_above(size) {
        (u128::from(digits), count)
    } else {
        // The last eight digits are written with the zeros they start with.
        let (first, count) = few_digits_above(size / EIGHT)?;
        let last = eight_digits(size % EIGHT) | ZEROS;

        (u128::from(first) | (u128::from(last) << (count * 8)), count + WORD)
    };
    if value >= 0 {
        return Some((digits, count));
    }

    (count < UNKEPT).then(|| ((digits << 8) | u128::from(b'-'), count + 1))
}

/// The first number of nine digits.
const EIGHT: u64 = 100_000_000;

/// Eight times the digit 0.
const ZEROS: u64 = 0x3030_3030_3030_3030;

/// The value of each of the eight digits of a number, the first of them in the lowest byte.
#[inline]
fn eight_digits(value: u64) -> u64 {
    // Each step parts every number the word holds in two of half as many digits, by the inverse of a power of ten.
    let fours = (value / 10_000) | ((value % 10_000) << 32);
    let high = ((fours * 10_486) >> 20) & 0x0000_007F_0000_007F;
    let twos = high | ((fours - high * 100) << 16);
    let high = ((twos * 103) >> 10) & 0x000F_000F_000F_000F;

    high | ((twos - high * 10) << 8)
}

/// A number in decimal that takes eight bytes at most, its sign among them, in one word with the first byte lowest, and
/// how many they are.
#[inline]
fn few_digits(value: i64) -> Option<(u64, usize)> {
    if value < 0 {
        let (digits, count) = few_digits_above(value.unsigned_abs()).filter(|(_, count)| *count < WORD)?;

        return Some(((digits << 8) | u64::from(b'-'), count + 1));
    }

    few_digits_above(value.cast_unsigned())
}

#[inline]
fn few_digits_above(value: u64) -> Option<(u64, usize)> {
    if value < 10 {
        return Some((u64::from(b'0') + value, 1));
    }
    if value >= EIGHT {
        return None;
    }
    let digits = eight_digits(value);
    let zeros = digits.trailing_zeros() / 8;

    Some(((digits | ZEROS) >> (zeros * 8), WORD - zeros as usize))
}

/// How many bytes `value` takes in decimal.
#[inline]
pub(crate) fn decimal_length(value: i64) -> usize {
    let digits = value.unsigned_abs().checked_ilog10().map_or(1, |power| power as usize + 1);

    digits + usize::from(value < 0)
}

/// Writes `value` in decimal.
///
/// # Safety
///
/// `room` takes `length` bytes, which [`decimal_length`] gave.
#[inline]
pub(crate) unsafe fn write_decimal(value: i64, room: *mut u8, length: usize) {
    const PAIRS: [[u8; 2]; 100] = {
        let mut pairs = [[0; 2]; 100];
        let mut number = 0u8;
        while number < 100 {
            pairs[number as usize] = [b'0' + number / 10, b'0' + number % 10];
            number += 1;
        }

        pairs
    };

    let mut left = value.unsigned_abs();
    let mut end = length;
    while left >= 100 {
        let pair = PAIRS[usize::try_from(left % 100).unwrap_or(0)];
        left /= 100;
        end -= 2;
        // SAFETY: the caller's contract above: the digits left take the bytes before `end`.
        let place = unsafe { room.add(end) };
        // SAFETY: as above.
        unsafe { place.cast::<[u8; 2]>().write(pair) };
    }
    let [ten, one] = PAIRS[usize::try_from(left).unwrap_or(0)];
    // SAFETY: as above.
    let place = unsafe { room.add(end - 1) };
    // SAFETY: as above.
    unsafe { place.write(one) };
    if left >= 10 {
        // SAFETY: as above.
        let place = unsafe { room.add(end - 2) };
        // SAFETY: as above.
        unsafe { place.write(ten) };
    }
    if value < 0 {
        // SAFETY: the sign is the first byte.
        unsafe { room.write(b'-') };
    }
}

/// The `string` that holds each of `count` parts one after another: texts, and an `int` for each bit set in `ints`.
///
/// # Safety
///
/// `parts` points at `count` words, and each text among them stays unchanged during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_text_join(parts: *const u64, count: usize, ints: u64) -> Text {
    // SAFETY: the caller's contract above.
    let parts = Parts { words: unsafe { std::slice::from_raw_parts(parts, count) }, ints };

    parts.short().unwrap_or_else(|| join_longer(&parts))
}

/// As [`sharp_text_join`], of parts that are longer than two words together.
///
/// # Safety
///
/// As there.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_text_join_longer(parts: *const u64, count: usize, ints: u64) -> Text {
    // SAFETY: the caller's contract above.
    join_longer(&Parts { words: unsafe { std::slice::from_raw_parts(parts, count) }, ints })
}

#[inline(never)]
fn join_longer(parts: &Parts<'_>) -> Text {
    // SAFETY: the parts write as many bytes as they are long.
    let write = |room: *mut u8| unsafe { parts.write(room) };

    // SAFETY: as above.
    unsafe { Text::inline(parts.length(), write) }
}

/// Adds the parts at the end of the text in the slot, as [`sharp_text_join`] joins them. A text no one else holds grows
/// where it is, so a loop that adds to one takes time for what it adds alone.
///
/// # Safety
///
/// As [`sharp_text_join`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_text_append(text: &mut Text, parts: *const u64, count: usize, ints: u64) {
    // SAFETY: the caller's contract above.
    let parts = Parts { words: unsafe { std::slice::from_raw_parts(parts, count) }, ints };
    let mut itself = false;
    parts.each(|part| itself |= part.is_ok_and(|part| part.0.same(&text.0)));
    // A second holder has the text copied, so the part stays as it is.
    let held = itself.then(|| text.clone());
    // SAFETY: the parts write as many bytes as they are long.
    let write = |room: *mut u8| unsafe { parts.write(room) };
    // SAFETY: as above.
    unsafe { text.append(parts.length(), write) };
    drop(held);
}

/// Adds one text at the end of the text the slot holds, as [`sharp_text_append`] does.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_append_one(text: &mut Text, part: ManuallyDrop<Text>) {
    // Most calls add a short text to one that has room for it.
    if !text.add_short(&part) {
        append_longer(text, part);
    }
}

/// How many bytes go from `end` on, where `last` is the last place with room for a word.
#[inline]
fn room_from(end: *mut u8, last: *const u8) -> usize {
    (last.addr() + WORD).saturating_sub(end.addr())
}

/// Copies a text of a word or two at most into the room of a loop that adds to it, and gives where the next byte goes.
/// Gives null for any other text.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_lift(text: ManuallyDrop<Text>, room: &mut [[u8; WORD]; 3]) -> Option<&mut u8> {
    if text.len() > UNKEPT {
        return None;
    }
    let (first, next) = text.words();
    [room[0], room[1]] = [word_bytes(first), word_bytes(next)];

    room.as_flattened_mut().get_mut(text.len())
}

/// The text a loop wrote into its room, from `start` to `end`, in place of the one it had before.
///
/// # Safety
///
/// The two are places of one room, whose bytes between them are written.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_text_lay(before: Text, start: *const u8, end: *const u8) -> Text {
    drop(before);

    // SAFETY: the caller's contract above.
    Text::copied(unsafe { std::slice::from_raw_parts(start, end.addr() - start.addr()) })
}

/// Writes the text at the end of one that a loop adds to, and gives where the next byte goes, or null where the text has
/// no room for it.
///
/// # Safety
///
/// The memory from `end` on is the text's own, up to a word past `last`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_text_write(end: *mut u8, last: *const u8, part: ManuallyDrop<Text>) -> *mut u8 {
    let room = room_from(end, last);
    if part.len() <= UNKEPT && room >= UNKEPT {
        let (first, next) = part.words();
        // SAFETY: the room takes two words.
        unsafe { end.cast::<[[u8; WORD]; 2]>().write([word_bytes(first), word_bytes(next)]) };
    } else if part.len() <= room {
        // SAFETY: the room takes the bytes.
        unsafe { copy_to(end, &part) };
    } else {
        return std::ptr::null_mut();
    }

    // SAFETY: the bytes end inside the room.
    unsafe { end.add(part.len()) }
}

/// Writes a number in decimal as [`sharp_text_write`] writes a text.
///
/// # Safety
///
/// As for [`sharp_text_write`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_text_write_int(end: *mut u8, last: *const u8, value: i64) -> *mut u8 {
    if end.cast_const() <= last
        && let Some((digits, length)) = few_digits(value)
    {
        // SAFETY: the room takes a word.
        unsafe { end.cast::<[u8; WORD]>().write(word_bytes(digits)) };

        // SAFETY: as above.
        return unsafe { end.add(length) };
    }
    let length = decimal_length(value);
    if length > room_from(end, last) {
        return std::ptr::null_mut();
    }
    // SAFETY: the room takes the digits.
    unsafe { write_decimal(value, end, length) };

    // SAFETY: the digits end inside the room.
    unsafe { end.add(length) }
}

/// Adds a number in decimal at the end of the text the slot holds, as [`sharp_text_append`] does.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_append_int(text: &mut Text, value: i64) {
    let length = decimal_length(value);
    // SAFETY: the room takes the digits.
    let write = |room: *mut u8| unsafe { write_decimal(value, room, length) };
    // SAFETY: the digits are as many as the length says.
    unsafe { text.append(length, write) };
}

/// Writes a part of a text as [`sharp_text_write`] does. Gives null too where a place is outside the text, or no byte of
/// it.
///
/// # Safety
///
/// As for [`sharp_text_write`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_text_write_cut(
    end: *mut u8,
    last: *const u8,
    of: ManuallyDrop<Text>,
    start: i64,
    stop: i64,
    ends: bool,
) -> *mut u8 {
    let stop = if ends { usize::try_from(stop).ok() } else { Some(of.len()) };
    let part = usize::try_from(start).ok().zip(stop).and_then(|(start, stop)| of.get(start..stop));
    let Some(part) = part.filter(|part| part.len() <= room_from(end, last) && of.is_ascii()) else {
        return std::ptr::null_mut();
    };
    // SAFETY: the room takes the bytes.
    unsafe { copy_to(end, part) };

    // SAFETY: the bytes end inside the room.
    unsafe { end.add(part.len()) }
}

#[inline(never)]
extern "C" fn append_longer(text: &mut Text, part: ManuallyDrop<Text>) {
    // A second holder has the text copied, so a part that is the text itself stays as it is.
    let held = part.0.same(&text.0).then(|| text.clone());
    // SAFETY: the room takes the part's bytes.
    let write = |room: *mut u8| unsafe { copy_to(room, &part) };
    // SAFETY: the copy writes each of the bytes.
    unsafe { text.append(part.len(), write) };
    drop(held);
}

/// The text with none of its bytes, for a loop that adds others to it.
///
/// It is `text` itself, where only its local holds it, with room for as many as it had, and else `empty`. `text` is null
/// before the first turn.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_emptied(text: Option<ManuallyDrop<Text>>, empty: ManuallyDrop<Text>) -> Text {
    let Some(text) = text.filter(|text| text.holders() == 1 && (1..=MOST_KEPT).contains(&text.len())) else {
        return Text::clone(&empty);
    };
    if !std::ptr::eq(text.0.header().table.get(), &raw const GROWN) {
        return Text::grown(Vec::with_capacity(text.len().max(WORD).next_power_of_two() * 2));
    }
    // SAFETY: a grown text's object holds a `Grown`, and this is its only holder.
    let grown = unsafe { &mut text.0.0.cast::<Object<Grown>>().as_mut().body };
    grown.held.bytes.length = 0;
    grown.held.hash = AtomicU64::new(ASCII);

    Text::clone(&text)
}

/// The most bytes a text had that [`sharp_text_emptied`] keeps the room of.
const MOST_KEPT: usize = 1 << 20;

/// Adds the characters of a text from `start` to `stop`, or to its end where nothing `ends` them, to the text in the
/// slot. Gives false and adds none where a place is outside the text, or no byte of it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_append_cut(
    text: &mut Text,
    of: ManuallyDrop<Text>,
    start: i64,
    stop: i64,
    ends: bool,
) -> bool {
    let stop = if ends { usize::try_from(stop).ok() } else { Some(of.len()) };
    let part = usize::try_from(start).ok().zip(stop).and_then(|(start, stop)| of.get(start..stop));
    let Some(part) = part.filter(|_| !of.0.same(&text.0) && of.is_ascii()) else {
        return false;
    };
    text.add_ascii(part);

    true
}

/// The memory a caller has for a text that lasts as long as one call reads it: a header, where the bytes are and how
/// many, and then a short text's own two words or a longer one's hash.
pub type CutRoom = [u64; 5];

/// Writes a part of a text into the caller's room as a text no holder frees.
///
/// The part goes from `start` to `stop`, or to the end where nothing `ends` it, and its bytes stay in `of`. Gives false
/// where a place is outside the text, or no byte of it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_cut(
    room: &mut std::mem::MaybeUninit<CutRoom>,
    of: ManuallyDrop<Text>,
    start: i64,
    stop: i64,
    ends: bool,
) -> bool {
    let (start, stop) = (start as u64, if ends { stop as u64 } else { of.len() as u64 });
    let is_inline = std::ptr::eq(of.0.header().table.get(), &raw const INLINE);
    // A place below 0 is one far past the end here.
    if !is_inline || start >= stop || stop > of.len().min(UNKEPT) as u64 {
        return cut_longer(room, &of, start, stop);
    }
    let bytes = of.bytes().start.cast::<u64>();
    // SAFETY: an inline text starts where a word does, and its memory goes on to the end of the last one.
    let first = unsafe { bytes.read() };
    let last = if of.len() > WORD {
        // SAFETY: as above, as the text goes on past the first word.
        let last = unsafe { bytes.add(1) };
        // SAFETY: as above.
        unsafe { last.read() }
    } else {
        0
    };
    if (first | last) & HIGH != 0 {
        return false;
    }
    let length = stop - start;
    let held = (u128::from(first) | (u128::from(last) << 64)) >> (8 * start as u32);
    let held = held & (u128::MAX >> (u128::BITS - 8 * length as u32));
    lay_cut(room, &INLINE, None, length as usize, (held as u64, (held >> 64) as u64));

    true
}

/// [`sharp_text_cut`] of any text.
#[inline(never)]
fn cut_longer(room: &mut std::mem::MaybeUninit<CutRoom>, of: &Text, start: u64, stop: u64) -> bool {
    if start > stop || stop > of.len() as u64 || !of.is_ascii() {
        return false;
    }
    // Its bytes are ASCII, as the whole text's are.
    lay_part(room, &of[start as usize..stop as usize], ASCII);

    true
}

/// Writes the part of a text into the caller's room as a text no holder frees. Its bytes, of which `checked` says what
/// they are, or 0 where that is not known, stay where they are.
pub(crate) fn lay_part(room: &mut std::mem::MaybeUninit<CutRoom>, part: &[u8], checked: u64) {
    if part.len() <= UNKEPT {
        lay_cut(room, &INLINE, None, part.len(), (word_of(part, 0), word_of(part, WORD)));
    } else {
        lay_cut(room, &CUT, Some(NonNull::from(part).cast()), part.len(), (checked, 0));
    }
}

/// Writes a text of the length into the room, whose bytes are where `start` says, or else the two words after it.
#[inline(always)]
fn lay_cut(
    room: &mut std::mem::MaybeUninit<CutRoom>,
    table: &'static Table,
    start: Option<NonNull<u8>>,
    length: usize,
    words: (u64, u64),
) {
    let room = NonNull::from(room).cast::<Object<Bytes>>();
    // SAFETY: the room goes on past what every text's object starts with.
    let rest = unsafe { room.add(1) }.cast::<(u64, u64)>();
    // SAFETY: the room holds these two words after that.
    unsafe { rest.write(words) };
    let header = Header { holders: Cell::new(IN_ROOM), table: TableCell::new(table) };
    // SAFETY: the room is the caller's own, and nothing else names it.
    unsafe { room.write(Object { header, body: Bytes { start: start.unwrap_or(rest.cast()), length } }) };
}

/// `value` in decimal after as many of the byte `padding` as make it `length` long, where that takes two words at most,
/// with the first byte lowest, and how long it is.
fn padded(value: i64, length: i64, padding: u8) -> Option<(u128, usize)> {
    let (digits, count) = digits(value)?;
    let length = usize::try_from(length).unwrap_or_default().max(count);
    if length == count {
        return Some((digits, count));
    }
    let bits = 8 * (length - count) as u32;
    let before = (u128::MAX / 255 * u128::from(padding)) & u128::MAX.checked_shr(u128::BITS.checked_sub(bits)?)?;

    (length <= UNKEPT).then(|| (before | (digits << bits), length))
}

/// `value` in decimal after as many of the byte `padding`, which is ASCII, as make it `length` long.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_int_padded(value: i64, length: i64, padding: i64) -> Text {
    let padding = padding as u8;
    if let Some((words, length)) = padded(value, length, padding) {
        return Text::of_words((words as u64, (words >> 64) as u64), length);
    }

    crate::builtin::padded_before(value.to_string().as_bytes(), length, padding)
}

/// As [`sharp_text_int_padded`], as a text that lies in the caller's room. Gives false where that is too small.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_int_padded_cut(
    room: &mut std::mem::MaybeUninit<CutRoom>,
    value: i64,
    length: i64,
    padding: i64,
) -> bool {
    let Some((words, length)) = padded(value, length, padding as u8) else {
        return false;
    };
    lay_cut(room, &INLINE, None, length, (words as u64, (words >> 64) as u64));

    true
}

/// A text that lives on, of one that may lie in the room of a compiled function.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_kept(text: ManuallyDrop<Text>) -> Text {
    text.kept_alive()
}

/// `value` in decimal.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_int(value: i64) -> Text {
    if let Some((digits, length)) = few_digits(value) {
        return Text::of_words((digits, 0), length);
    }
    let length = decimal_length(value);

    // SAFETY: the number writes as many bytes as it is long.
    let write = |room: *mut u8| unsafe { write_decimal(value, room, length) };

    // SAFETY: as above.
    unsafe { Text::inline(length, write) }
}

/// Whether two `string?`s are both null or hold the same bytes. The caller stays the holder of each.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_equals(left: ManuallyDrop<Option<Text>>, right: ManuallyDrop<Option<Text>>) -> bool {
    match (&*left, &*right) {
        (Some(left), Some(right)) => left.0.same(&right.0) || left.same(right),
        (None, None) => true,
        _ => false,
    }
}

/// The order of two `string`s by their bytes: -1, 0 or 1. The caller stays the holder of each.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_compare(left: ManuallyDrop<Text>, right: ManuallyDrop<Text>) -> i64 {
    let (one, two) = (left.start_word(), right.start_word());
    if one != two {
        return one.cmp(&two) as i64;
    }
    if left.len().max(right.len()) <= WORD {
        return left.len().cmp(&right.len()) as i64;
    }

    left[WORD.min(left.len())..].cmp(&right[WORD.min(right.len())..]) as i64
}

/// The parts of a `Vec` at fixed places, which compiled code reads the elements and the length from: what a `List`
/// object holds, and the values of an array that is a list, which are not `LISTED`.
#[derive(Debug)]
#[repr(C)]
pub(crate) struct Elements<T, const LISTED: bool = true> {
    start: NonNull<T>,
    length: usize,
    /// The elements there is room for from the start on, and 0 where they lie in the memory of the list's own object,
    /// which has no more room. Where that has some, they start [`WITHIN`] the object: see [`Elements::are_within`].
    /// Where elements went from the front, it is negative, and holds how many went beside the room: see [`Elements::room`].
    capacity: isize,
}

/// The bit of a capacity from which on it holds how many elements went from the front, and the most it holds. Compiled
/// code reads and writes it as well.
const BEFORE: u32 = 40;
const MOST_BEFORE: usize = (1 << (isize::BITS - 1 - BEFORE)) - 1;

/// Where the elements start from their list's body on, in an object made with room for some.
const WITHIN: usize = 32;

/// The least bytes of elements that a list's own object has a place for. It then goes on past [`WITHIN`], so no other
/// memory starts there once its elements moved out.
const LEAST_BESIDE: usize = 16;

/// The elements that a list has room for from its first one on.
const LEAST_ROOM: usize = 4;

/// The memory of a list's object, and where the elements after its body start.
type Room<T> = (NonNull<Object<Elements<T>>>, NonNull<T>);

/// The most bytes of elements a list's own object holds.
const BESIDE: usize = 1024;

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

impl<T, const LISTED: bool> Elements<T, LISTED> {
    pub(crate) fn new(elements: Vec<T>) -> Self {
        let mut elements = ManuallyDrop::new(elements);
        // SAFETY: a `Vec`'s pointer is never null.
        let start = unsafe { NonNull::new_unchecked(elements.as_mut_ptr()) };

        Self { start, length: elements.len(), capacity: elements.capacity().cast_signed().max(0) }
    }

    /// How many elements went from the front, whose places lie before the start, and how many there is room for from
    /// the start on.
    #[inline]
    fn room(&self) -> (usize, usize) {
        let held = self.capacity.cast_unsigned();
        if self.capacity >= 0 {
            return (0, held);
        }

        ((held >> BEFORE) & MOST_BEFORE, held & ((1 << BEFORE) - 1))
    }

    /// Says how many elements went from the front, and how many there is room for from the start on.
    fn set_room(&mut self, gone: usize, room: usize) {
        self.capacity =
            if gone == 0 { room.cast_signed() } else { isize::MIN | ((gone << BEFORE) | room).cast_signed() };
    }

    /// The elements there is room for.
    pub(crate) fn capacity(&self) -> usize {
        self.room().1
    }

    /// Takes the first element out, whose place stays free before the others until they move back to it.
    fn remove_first(&mut self) -> T {
        let (gone, room) = self.room();
        // SAFETY: the list has a first element.
        let removed = unsafe { self.start.read() };
        // SAFETY: the next element is one of the list's too, or the end.
        self.start = unsafe { self.start.add(1) };
        self.length -= 1;
        if !self.are_beside_with(self.length + 1) {
            self.set_room(gone + 1, room - 1);
            if self.length == 0 || gone + 1 == MOST_BEFORE {
                self.move_back();
            }
        }

        removed
    }

    /// Moves the elements back to where their room starts.
    fn move_back(&mut self) {
        let (gone, room) = self.room();
        if gone > 0 {
            // SAFETY: the places before the start are the list's.
            let first = unsafe { self.start.sub(gone) };
            // SAFETY: the elements move inside their room.
            unsafe { first.copy_from(self.start, self.length) };
            self.start = first;
            self.set_room(0, gone + room);
        }
    }

    /// Changes the elements as a `Vec`'s.
    pub(crate) fn change<R>(&mut self, change: impl FnOnce(&mut Vec<T>) -> R) -> R {
        self.move_out(self.length);
        self.move_back();
        // SAFETY: the parts are a `Vec`'s, which go back into `self` once it has changed. `change` unwinds only out of a
        // process that ends, as no runtime function returns from a panic.
        let mut held = unsafe { Vec::from_raw_parts(self.start.as_ptr(), self.length, self.capacity()) };
        let given = change(&mut held);
        std::mem::forget(std::mem::replace(self, Self::new(held)));

        given
    }

    /// Whether the elements lie in the memory of the list's own object.
    fn are_beside(&self) -> bool {
        self.are_beside_with(self.length) || self.are_within()
    }

    /// Whether the elements lie in the list's own object, which was made with room for more of them. Other memory may
    /// start where they would lie past an object that ends before, so its table says whether it goes on so far.
    fn are_within(&self) -> bool {
        let (gone, room) = self.room();
        let first = self.start.addr().get().wrapping_sub(gone * size_of::<T>());
        let body = std::ptr::from_ref(self);
        if !LISTED || room + gone == 0 || first != body.addr() + WITHIN {
            return false;
        }
        // SAFETY: a list's elements are the body of its object, whose header comes right before it. Those on the stack
        // have none, and no elements of theirs start there.
        let header = unsafe { body.byte_sub(offset_of!(Object<Self>, body)) }.cast::<Header>();
        // SAFETY: as above.
        let header = unsafe { &*header };

        header.table.get().numbered & HOLDS != 0
    }

    fn are_beside_with(&self, length: usize) -> bool {
        size_of::<T>() > 0 && self.capacity == 0 && length > 0
    }

    /// Moves elements that lie beside the object to a `Vec`'s memory, with room for `room` of them.
    fn move_out(&mut self, room: usize) {
        if self.are_beside() {
            let mut held = Vec::with_capacity(room.max(self.length));
            // SAFETY: the room takes them all, and the place they leave is read no more.
            unsafe { self.start.as_ptr().copy_to_nonoverlapping(held.as_mut_ptr(), self.length) };
            // SAFETY: the copy wrote each of them.
            unsafe { held.set_len(self.length) };
            std::mem::forget(std::mem::replace(self, Self::new(held)));
        }
    }

    /// Adds `element` at the end.
    #[inline]
    pub(crate) fn push(&mut self, element: T) {
        if self.length.cast_signed() >= self.capacity {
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
        let (gone, room) = self.room();
        if gone > 0 && self.length < room {
            return;
        }
        // Half the room went from the front, so as many elements were taken as move now.
        if gone > self.length {
            self.move_back();
            return;
        }
        if self.are_beside() || size_of::<T>() == 0 {
            self.move_out(self.length * 2);
            return;
        }
        self.move_back();
        let room = gone + room;
        let more = (room * 2).max(LEAST_ROOM);
        let bytes = |count: usize| {
            let Ok(layout) = std::alloc::Layout::array::<T>(count) else {
                panic!("no memory holds a list of {count} elements")
            };

            layout
        };
        let memory = if room == 0 {
            // SAFETY: the size is not zero.
            unsafe { std::alloc::alloc(bytes(more)) }
        } else {
            // SAFETY: the room is a `Vec`'s of so many elements, whose memory came from the allocator.
            unsafe { std::alloc::realloc(self.start.as_ptr().cast(), bytes(room), bytes(more).size()) }
        };
        let Some(memory) = NonNull::new(memory) else { std::alloc::handle_alloc_error(bytes(more)) };
        self.start = memory.cast();
        self.set_room(0, more);
    }

    /// Lets go of every element, and keeps their room. A `__destruct` that one runs finds none of them left.
    fn clear(&mut self) {
        let held = std::ptr::slice_from_raw_parts_mut(self.start.as_ptr(), self.length);
        self.length = 0;
        self.move_back();
        // SAFETY: the elements were the list's, which names none of them any more, and their room stays as it is.
        unsafe { std::ptr::drop_in_place(held) };
    }

    /// Forgets every element, so a drop frees their room with no step an element. The caller knows none has one to drop.
    pub(crate) fn forget(&mut self) {
        self.length = 0;
    }
}

impl<T, const LISTED: bool> Deref for Elements<T, LISTED> {
    type Target = [T];

    #[inline]
    fn deref(&self) -> &[T] {
        // SAFETY: `start` points at `length` elements.
        unsafe { std::slice::from_raw_parts(self.start.as_ptr(), self.length) }
    }
}

impl<T, const LISTED: bool> DerefMut for Elements<T, LISTED> {
    #[inline]
    fn deref_mut(&mut self) -> &mut [T] {
        // SAFETY: as above, and `self` is held alone.
        unsafe { std::slice::from_raw_parts_mut(self.start.as_ptr(), self.length) }
    }
}

impl<T: Clone, const LISTED: bool> Clone for Elements<T, LISTED> {
    fn clone(&self) -> Self {
        Self::new(self.to_vec())
    }
}

/// What a `List` holds.
pub trait Element: 'static {
    /// Whether one can lead back to an object that holds it, so the collector looks at a list of them.
    const COUNTS: bool = false;

    /// Whether this one can, now or later.
    fn leads(&self) -> bool {
        Self::COUNTS
    }
}

impl Element for i64 {}
impl<const COUNT: usize> Element for Wide<COUNT> {}
impl Element for f64 {}
impl Element for bool {}
impl Element for Text {}

impl Element for Reference {
    const COUNTS: bool = true;

    #[inline]
    fn leads(&self) -> bool {
        let table = self.header().table.get();

        table.numbered & LEADS != 0 || table.visit.is_some()
    }
}

impl Element for Held {
    const COUNTS: bool = true;
}

impl Element for Slot {
    const COUNTS: bool = true;
}

impl Element for Keyed {
    const COUNTS: bool = true;
}

impl<T: Element> Element for List<T> {
    const COUNTS: bool = T::COUNTS;
}

impl<T: Element> Body for Elements<T> {
    const VISIT: Option<Visit> = if T::COUNTS { Some(visit_elements::<T>) } else { None };
}

/// Visits each element of a list of counted objects, which [`Element::COUNTS`] says it is.
unsafe extern "C" fn visit_elements<T>(object: NonNull<Header>, each: Each, context: *mut c_void)
where
    T: 'static,
{
    let any = size_of::<T>() == size_of::<Held>();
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

impl<T, const LISTED: bool> Drop for Elements<T, LISTED> {
    fn drop(&mut self) {
        if self.are_beside() {
            // SAFETY: the elements are the list's, and their memory goes with its object.
            unsafe { std::ptr::drop_in_place(std::ptr::slice_from_raw_parts_mut(self.start.as_ptr(), self.length)) };
            return;
        }
        // SAFETY: the elements are the list's.
        unsafe { std::ptr::drop_in_place(std::ptr::slice_from_raw_parts_mut(self.start.as_ptr(), self.length)) };
        let (gone, room) = self.room();
        // SAFETY: the room starts before the elements that went.
        let first = unsafe { self.start.sub(gone) };
        // SAFETY: the parts are those `new` took from a `Vec`, or that a push left in one.
        drop(unsafe { Vec::from_raw_parts(first.as_ptr(), 0, gone + room) });
    }
}

/// A `List<T>`. A function takes it for the one `T` the compiler knows, so no element is tested while it runs.
#[repr(transparent)]
#[derive(Debug)]
pub struct List<T>(Reference, PhantomData<T>);

impl<T: Element> List<T> {
    #[must_use]
    pub fn new(elements: Vec<T>) -> Self {
        let green = T::COUNTS && !elements.iter().any(T::leads);
        let list = Reference::new(Elements::new(elements));
        if green {
            list.header().table.set(Object::<Elements<T>>::GREEN);
        }

        Self(list, PhantomData)
    }

    /// The memory of an object with `count` elements after its body, and where they start. None where they are too many
    /// or none.
    #[inline]
    fn room_beside(count: usize) -> Option<Room<T>> {
        let size = count * size_of::<T>();
        if size == 0 || size > BESIDE || align_of::<T>() > align_of::<Header>() {
            return None;
        }
        let own = size_of::<Object<Elements<T>>>();
        // SAFETY: the alignment is a power of two, and the size is small.
        let layout = unsafe {
            let whole = crate::allocator::whole(own + size.max(LEAST_BESIDE));

            std::alloc::Layout::from_size_align_unchecked(whole, align_of::<Header>())
        };
        // SAFETY: the layout holds the object at least.
        let Some(object) = NonNull::new(unsafe { std::alloc::alloc(layout) }) else {
            std::alloc::handle_alloc_error(layout);
        };
        // SAFETY: the memory goes on for the elements from here.
        let start = unsafe { object.add(own) }.cast::<T>();

        Some((object.cast(), start))
    }

    /// A list of no element, in whose object there is room for `count` of them where they take at most `most` bytes.
    fn with_room(count: usize, most: usize) -> Option<Self> {
        let size = count.checked_mul(size_of::<T>()).filter(|&size| size > 0 && size <= most)?;
        if align_of::<T>() > align_of::<Header>() {
            return None;
        }
        let own = offset_of!(Object<Elements<T>>, body) + WITHIN;
        // SAFETY: the alignment is a power of two, and the size is small.
        let layout = unsafe {
            std::alloc::Layout::from_size_align_unchecked(crate::allocator::whole(own + size), align_of::<Header>())
        };
        // SAFETY: the layout holds the object at least.
        let Some(object) = NonNull::new(unsafe { std::alloc::alloc(layout) }) else {
            std::alloc::handle_alloc_error(layout);
        };
        // SAFETY: the memory goes on for the elements from here.
        let start = unsafe { object.add(own) }.cast::<T>();
        let table = if T::COUNTS { Object::<Elements<T>>::BESIDE_GREEN } else { Object::<Elements<T>>::BESIDE };
        let header = Header { holders: Cell::new(1), table: TableCell::new(table) };
        let object = object.cast::<Object<Elements<T>>>();
        // SAFETY: the memory is the object's, and nothing else names it.
        unsafe { object.write(Object { header, body: Elements { start, length: 0, capacity: count.cast_signed() } }) };

        Some(Self(Reference(object.cast()), PhantomData))
    }

    pub(crate) fn into_reference(self) -> Reference {
        self.0
    }

    /// The list of the first of up to `count` elements that `write` writes, as many as it says, in the memory of its
    /// object.
    pub(crate) fn written(count: usize, write: impl FnOnce(&mut [MaybeUninit<T>]) -> usize) -> Self {
        let Some(list) = Self::with_room(count, usize::MAX) else {
            return Self::new(Vec::new());
        };
        // SAFETY: a `List<T>` refers to an object whose body is `Elements<T>`, and nothing else names this one.
        let elements = unsafe { &mut list.0.0.cast::<Object<Elements<T>>>().as_mut().body };
        // SAFETY: there is room for `count` elements from the start on.
        let room = unsafe { std::slice::from_raw_parts_mut(elements.start.as_ptr().cast::<MaybeUninit<T>>(), count) };
        elements.length = write(room);

        list
    }

    /// The list of the `count` elements that `elements` gives, in the memory of its object where they are few.
    pub(crate) fn beside(count: usize, elements: impl Iterator<Item = T>) -> Self {
        let Some((object, start)) = Self::room_beside(count) else {
            return Self::new(elements.collect());
        };
        let (mut length, mut leads) = (0, false);
        for element in elements.take(count) {
            leads |= T::COUNTS && element.leads();
            // SAFETY: there is a place for each of `count` elements.
            let place = unsafe { start.add(length) };
            // SAFETY: as above.
            unsafe { place.write(element) };
            length += 1;
        }
        let table =
            if T::COUNTS && !leads { Object::<Elements<T>>::BESIDE_GREEN } else { Object::<Elements<T>>::BESIDE };
        let header = Header { holders: Cell::new(1), table: TableCell::new(table) };
        // SAFETY: the memory is the object's, and nothing else names it.
        unsafe { object.write(Object { header, body: Elements { start, length, capacity: 0 } }) };

        Self(Reference(object.cast()), PhantomData)
    }

    /// A new list of the elements.
    pub(crate) fn copy_of(elements: &[T]) -> Self
    where
        T: Clone,
    {
        let length = elements.len();
        if !std::mem::needs_drop::<T>()
            && let Some((object, start)) = Self::room_beside(length)
        {
            // SAFETY: there is a place for each element, and none has a holder to count.
            unsafe { copy_elements(elements, start) };
            let header = Header { holders: Cell::new(1), table: TableCell::new(Object::<Elements<T>>::BESIDE) };
            // SAFETY: the memory is the object's, and nothing else names it.
            unsafe { object.write(Object { header, body: Elements { start, length, capacity: 0 } }) };

            return Self(Reference(object.cast()), PhantomData);
        }

        Self::beside(length, elements.iter().cloned())
    }

    /// The list of the elements: `last`, with them in place of its own, where only the caller holds it and it has as
    /// many, and else a new one. Code that cuts a list into parts of one size then makes one list for all of them.
    pub(crate) fn again(last: Option<&Self>, elements: &[T]) -> Self
    where
        T: Clone,
    {
        // The collector keeps account of what a list of objects leads to, so such a list is a new one each time.
        let Some(last) = last.filter(|last| !T::COUNTS && last.holders() == 1 && last.len() == elements.len()) else {
            return Self::copy_of(elements);
        };
        // SAFETY: a `List<T>` refers to an object whose body is `Elements<T>`.
        let start = unsafe { last.0.body::<Elements<T>>() }.start;
        if !std::mem::needs_drop::<T>() {
            // SAFETY: the list has an element at each place, and nothing else holds it, so `elements` are others.
            unsafe { copy_elements(elements, start) };

            return Self(last.0.clone(), PhantomData);
        }
        for (at, element) in elements.iter().enumerate() {
            // SAFETY: the list has an element at each place.
            let place = unsafe { start.add(at) };
            // SAFETY: as above, and nothing else holds the list, so no other code reads it.
            drop(unsafe { place.replace(element.clone()) });
        }

        Self(last.0.clone(), PhantomData)
    }

    /// Has the list hold none of its elements any more, and drops none.
    ///
    /// # Safety
    ///
    /// Something else holds each of them now, and no other holder of the list reads it.
    pub(crate) unsafe fn gave_all(&self) {
        let object = self.0.0.cast::<Object<Elements<T>>>().as_ptr();
        // SAFETY: a `List<T>` refers to an object whose body is `Elements<T>`.
        let length = unsafe { &raw mut (*object).body.length };
        // SAFETY: as above, and the caller's contract.
        unsafe { length.write(0) };
    }

    /// Writes the elements of `part` over this list's own from `at` on, which no other thread reads or writes now.
    pub(crate) fn place(&self, at: usize, part: &[T])
    where
        T: Copy,
    {
        assert!(part.len() <= self.len().saturating_sub(at), "a part past the end of its list");
        // SAFETY: a `List<T>` refers to an object whose body is `Elements<T>`.
        let start = unsafe { self.0.body::<Elements<T>>() }.start;
        // SAFETY: the list has an element at each place.
        let place = unsafe { start.add(at) };
        // SAFETY: as above, and the caller says that no other thread uses them.
        unsafe { place.copy_from_nonoverlapping(NonNull::from(part).cast(), part.len()) };
    }

    /// Has the collector look at the list from now on, as it holds what leads to others.
    #[cold]
    fn lead(&self) {
        let beside: unsafe extern "C" fn(NonNull<Header>) = Object::<Elements<T>>::drop_beside;
        let is_beside = std::ptr::fn_addr_eq(self.0.header().table.get().free, beside);
        let table = if is_beside { Object::<Elements<T>>::BESIDE } else { Object::<Elements<T>>::TABLE };
        self.0.header().table.set(table);
    }

    /// Whether the list holds nothing that leads to others, and the collector has yet to be told of one that does.
    fn is_green(&self) -> bool {
        T::COUNTS && self.0.header().table.get().visit.is_none()
    }

    /// How many hold the list.
    #[must_use]
    pub fn holders(&self) -> u32 {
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
        let leads = T::COUNTS && element.leads();
        self.own()[index] = element;
        if leads && self.is_green() {
            self.lead();
        }
    }

    /// Has the list become a copy, which no other holder reads.
    #[cold]
    #[inline(never)]
    fn part(&mut self)
    where
        T: Clone,
    {
        // The one empty list that many hold becomes one whose first elements lie in its own object.
        let room = if self.is_empty() { Self::with_room(LEAST_ROOM, BESIDE) } else { None };
        *self = room.unwrap_or_else(|| Self::copy_of(self));
    }

    /// What the object holds, once no other holder reads it: a list with other holders becomes a copy first.
    #[inline]
    fn own(&mut self) -> &mut Elements<T>
    where
        T: Clone,
    {
        if self.holders() > 1 {
            self.part();
        }
        // SAFETY: a `List<T>` refers to an object whose body is `Elements<T>`, which no other holder reads.
        unsafe { &mut self.0.0.cast::<Object<Elements<T>>>().as_mut().body }
    }

    /// Adds `element` at the end. A list with other holders becomes a copy first, which they don't see change.
    pub fn add(&mut self, element: T)
    where
        T: Clone,
    {
        let leads = T::COUNTS && element.leads();
        self.own().push(element);
        if leads && self.is_green() {
            self.lead();
        }
    }

    /// Changes the elements as a `Vec`'s, and adds none. A list with other holders becomes a copy first, which they
    /// don't see change.
    pub fn change<R>(&mut self, change: impl FnOnce(&mut Vec<T>) -> R) -> R
    where
        T: Clone,
    {
        self.own().change(change)
    }

    /// Lets go of every element. A list with other holders becomes a new one, and they keep the elements.
    pub fn clear(&mut self)
    where
        T: Clone,
    {
        if self.holders() > 1 {
            *self = Self::new(Vec::new());
        } else {
            self.own().clear();
        }
    }

    /// Puts `element` at `index`, before the one there. A list with other holders becomes a copy first.
    pub fn insert(&mut self, index: usize, element: T)
    where
        T: Clone,
    {
        let leads = T::COUNTS && element.leads();
        self.change(|elements| elements.insert(index, element));
        if leads && self.is_green() {
            self.lead();
        }
    }

    /// Adds each of `more` at the end. A list with other holders becomes a copy first.
    pub fn extend(&mut self, more: &[T])
    where
        T: Clone,
    {
        self.change(|elements| elements.extend_from_slice(more));
        if self.is_green() && more.iter().any(T::leads) {
            self.lead();
        }
    }

    /// Puts `element` in place of the one at `index`, which it gives. A list with other holders becomes a copy first.
    pub fn replace(&mut self, index: usize, element: T) -> T
    where
        T: Clone,
    {
        let leads = T::COUNTS && element.leads();
        let held = std::mem::replace(&mut self.own()[index], element);
        if leads && self.is_green() {
            self.lead();
        }

        held
    }

    /// Takes the element at `index` out. A list with other holders becomes a copy first.
    ///
    /// # Panics
    ///
    /// When the list has no element at `index`.
    pub fn remove(&mut self, index: usize) -> T
    where
        T: Clone,
    {
        let elements = self.own();
        assert!(index < elements.length, "a list has the element that goes");
        if index == 0 {
            return elements.remove_first();
        }
        let later = elements.length - index - 1;
        // SAFETY: the element is one of the list's.
        let place = unsafe { elements.start.add(index) };
        // SAFETY: as above, and what stood after it takes its place.
        let removed = unsafe { place.read() };
        // SAFETY: the element after it is one of the list's too, or the end.
        let next = unsafe { place.add(1) };
        // SAFETY: the `later` elements are the ones from there on.
        unsafe { place.copy_from(next, later) };
        elements.length -= 1;

        removed
    }
}

/// Copies the elements to where `to` starts. Up to some hundred bytes go as two or four pieces of one size, from the
/// start and from the end, which may share bytes, so no call has to find out how many there are.
///
/// # Safety
///
/// `to` is other memory with room for the elements, and none of them has a holder to count.
#[inline]
unsafe fn copy_elements<T>(elements: &[T], to: NonNull<T>) {
    type Piece<const SIZE: usize> = [MaybeUninit<u8>; SIZE];

    let (from, to, size) = (elements.as_ptr().cast::<u8>(), to.as_ptr().cast::<u8>(), size_of_val(elements));
    /// Copies the pieces that start at these places.
    macro_rules! pieces {
        ($size:literal: $($at:expr),*) => {{
            // SAFETY: each piece lies within the elements, and within the room for them.
            let pieces = [$(unsafe { from.add($at).cast::<Piece<$size>>().read_unaligned() }),*];
            for (at, piece) in [$($at),*].into_iter().zip(pieces) {
                // SAFETY: as above.
                unsafe { to.add(at).cast::<Piece<$size>>().write_unaligned(piece) };
            }
        }};
    }
    match size {
        8..=16 => pieces!(8: 0, size - 8),
        17..=32 => pieces!(16: 0, size - 16),
        33..=64 => pieces!(32: 0, size - 32),
        65..=128 => pieces!(32: 0, 32, size - 64, size - 32),
        // SAFETY: the caller's contract above.
        _ => unsafe { to.copy_from_nonoverlapping(from, size) },
    }
}

impl<T> Clone for List<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone(), PhantomData)
    }
}

impl<T: Element> Deref for List<T> {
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
    List::beside(count, unsafe { std::slice::from_raw_parts(values, count) }.iter().copied())
}

/// The `List<bool>` of the `count` values at `values`.
///
/// # Safety
///
/// `values` points at `count` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_list_bytes(values: *const bool, count: usize) -> List<bool> {
    // SAFETY: the caller's contract above.
    List::beside(count, unsafe { std::slice::from_raw_parts(values, count) }.iter().copied())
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
    List::beside(count, values.iter().map(|value| ManuallyDrop::into_inner(unsafe { std::ptr::read(value) })))
}

/// Whether the objects of the list are more than the processor keeps near, and mostly lie far from the one before them,
/// so that no reader of the list finds the next one where it reads already.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_is_spread(values: ManuallyDrop<List<Reference>>) -> bool {
    const LOOKS: usize = 16;
    let places: &[Reference] = &values;
    let is_far =
        |run: &[Reference]| matches!(run, [one, next, ..] if one.0.addr().get().abs_diff(next.0.addr().get()) > FAR);

    places.len() >= LONG && places.chunks_exact(places.len() / LOOKS).filter(|run| is_far(run)).count() * 2 > LOOKS
}

const FAR: usize = 4096;
const LONG: usize = 4096;

/// The functions that make a `List` ahead of the elements code adds to it one by one, and that give back the room it has
/// too much of. Room nothing was written to takes no memory where the system gives it page by page.
macro_rules! rooms {
    ($($room:ident $most:ident $counted:ident $some:ident $fit:ident $element:ty;)*) => { $(
        /// A `List` of no element with room for `count` of them.
        #[unsafe(no_mangle)]
        pub extern "C" fn $room(count: usize) -> List<$element> {
            List::with_room(count, BESIDE).unwrap_or_else(|| List::new(Vec::with_capacity(count)))
        }

        /// A `List` of no element that takes at most `count` of them, with room for all where they are many.
        #[unsafe(no_mangle)]
        pub extern "C" fn $most(count: usize) -> List<$element> {
            let few = || List::with_room(count, SPARED);
            let many = || List::new(if count >= MANY { Vec::with_capacity(count) } else { Vec::new() });

            few().unwrap_or_else(many)
        }

        /// A `List` of no element, before a loop that counts `from` up to `to` and adds `times` elements in each turn,
        /// with room for `more` around it.
        #[unsafe(no_mangle)]
        pub extern "C" fn $counted(to: i64, from: i64, times: i64, more: i64) -> List<$element> {
            let count = to.saturating_sub(from).clamp(0, MOST_COUNTED).saturating_mul(times).saturating_add(more);

            let count = usize::try_from(count).unwrap_or(0);

            List::with_room(count, BESIDE).unwrap_or_else(|| List::new(Vec::with_capacity(count)))
        }

        /// A `List` of no element, before a loop that counts `from` up to `to` and adds an element in some turns, with
        /// room for each and for `more` where that is little.
        #[unsafe(no_mangle)]
        pub extern "C" fn $some(to: i64, from: i64, more: i64) -> List<$element> {
            let count = to.saturating_sub(from).max(0).saturating_add(more);

            List::with_room(usize::try_from(count).unwrap_or(0), SPARED_LESS).unwrap_or_else(|| List::new(Vec::new()))
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn $fit(list: &mut List<$element>) {
            let elements = list.own();
            if elements.capacity() >= MANY && elements.capacity() / 2 > elements.length {
                elements.change(Vec::shrink_to_fit);
            }
        }
    )* };
}

/// The most bytes a list has room for that may take none of them.
const SPARED: usize = 128;

/// As [`SPARED`], of a list whose room nobody gives back.
const SPARED_LESS: usize = 64;

/// How many elements a `List` has room for ahead of knowing how many it takes.
const MANY: usize = 1024;

/// The most turns of a loop a list has room for ahead: a loop that counts further may well end before its bound.
const MOST_COUNTED: i64 = 1 << 24;

rooms! {
    sharp_list_room_words sharp_list_most_words sharp_list_counted_words sharp_list_some_words sharp_list_fit_words i64;
    sharp_list_room_bytes sharp_list_most_bytes sharp_list_counted_bytes sharp_list_some_bytes sharp_list_fit_bytes bool;
    sharp_list_room_references sharp_list_most_references sharp_list_counted_references
        sharp_list_some_references sharp_list_fit_references Reference;
    sharp_list_room_mixed sharp_list_most_mixed sharp_list_counted_mixed sharp_list_some_mixed sharp_list_fit_mixed Held;
    sharp_list_room_twos sharp_list_most_twos sharp_list_counted_twos sharp_list_some_twos sharp_list_fit_twos Wide<2>;
    sharp_list_room_threes sharp_list_most_threes sharp_list_counted_threes sharp_list_some_threes sharp_list_fit_threes Wide<3>;
    sharp_list_room_fours sharp_list_most_fours sharp_list_counted_fours sharp_list_some_fours sharp_list_fit_fours Wide<4>;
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

    List::beside(count, values.iter().map(|&value| Held(value)))
}

/// The `List` of the values of `left`, then of `right`, which holds each one too.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_join_mixed(left: List<Held>, right: List<Held>) -> List<Held> {
    List::new([&*left, &*right].concat())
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
    List::new([&*left, &*right].concat())
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_join_bytes(left: List<bool>, right: List<bool>) -> List<bool> {
    List::new([&*left, &*right].concat())
}

/// The `List` of the objects of `left`, then of `right`, which holds each one too.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_join_references(left: List<Reference>, right: List<Reference>) -> List<Reference> {
    List::new([&*left, &*right].concat())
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

/// Has the collector look at a list of objects that compiled code is about to give one that leads to others.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_lead(list: ManuallyDrop<List<Reference>>) {
    list.lead();
}

/// Makes the slot the only holder of the list in it, which becomes a copy where it has another.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_own_word(list: &mut List<i64>) {
    list.own();
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_own_byte(list: &mut List<bool>) {
    list.own();
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_own_reference(list: &mut List<Reference>) {
    list.own();
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_own_mixed(list: &mut List<Held>) {
    list.own();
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
            (Key::Text(left), Key::Text(right)) => left.0.0 == right.0.0 || **left == **right,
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

/// One entry of a `Map`, a `Set` or an array that is no list, after its value's slot, which a `Set` has none of: with
/// the slot it is zend_hash.c's `Bucket`, 32 bytes as PHP's. Compiled code reads it where it lies, so its places are
/// fixed.
#[derive(Debug)]
#[repr(C)]
pub(crate) struct Entry {
    /// An int key itself, or the object of a `string` key. The first entry of a table, once removed, says here how many
    /// of those from it on were removed too, so a walk goes past them at once.
    word: u64,
    /// 0 for an int key. A `string` key's is the low 31 bits of its hash, under [`TEXT_KEY`].
    mark: u32,
    /// The entry after this one in its chain, [`END`], or [`GONE`] for one that was removed.
    next: u32,
}

const _: () = assert!(size_of::<Entry>() + size_of::<Slot>() == 32, "an entry is as large as PHP's");
const _: () = assert!(size_of::<Entry>() == size_of::<Slot>(), "a slot is as large as its entry");

pub const ENTRY: Layout = Layout {
    name: "Map's entry",
    offsets: &[offset_of!(Entry, word), offset_of!(Entry, mark), offset_of!(Entry, next)],
    size: Some(size_of::<Entry>()),
};

/// The bit of an entry's mark that says its key is a `string`.
const TEXT_KEY: u32 = 1 << 31;

/// The bit of the mark of a `string` that is not one byte. The mark of one that is says which byte.
const LONGER_KEY: u32 = 1 << 30;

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
    /// The entry of the key, whose hash is `hash`, and whose holder it becomes.
    #[inline]
    fn new(hash: u64, key: Key, next: u32) -> Self {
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

        Self { word, mark, next }
    }

    /// Whether the entry's key is an object, which the entry holds.
    #[inline]
    fn holds_object(&self) -> bool {
        self.mark != 0 && self.mark & TEXT_KEY == 0
    }

    /// The place an entry that was removed leaves.
    fn gone() -> Self {
        Self { word: 0, mark: 0, next: GONE }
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

    /// What picks the entry's chain: its key's [`Entries::hash`].
    #[inline]
    fn chained(&self) -> u64 {
        if self.mark == 0 { self.word } else { u64::from(self.mark) }
    }

    /// Whether the entry's key is the text, whose hash is `hash`.
    #[inline(always)]
    fn is_text(&self, hash: u64, text: &Text) -> bool {
        self.is_text_where(hash, text, |held| held.same(text))
    }

    /// Whether the entry's key is the text's own object.
    #[inline(always)]
    fn holds(&self, text: &Text) -> bool {
        self.mark & TEXT_KEY != 0 && self.word == text.0.0.as_ptr() as u64
    }

    /// As [`Self::is_text`], where `same` says whether another text is the same bytes.
    #[inline(always)]
    fn is_text_where(&self, hash: u64, text: &Text, same: impl Fn(&Text) -> bool) -> bool {
        self.mark == ((hash as u32) | TEXT_KEY)
            && (self.word == text.0.0.as_ptr() as u64 || matches!(&*self.key(), Key::Text(held) if same(held)))
    }

    /// Whether the entry's key is `key`, whose hash is `hash`.
    #[inline]
    fn is(&self, hash: u64, key: &Key) -> bool {
        match key {
            Key::Word(word) => self.mark == 0 && self.word == word.cast_unsigned(),
            Key::Text(text) => self.is_text(hash, text),
            Key::Object(object) => {
                self.mark == hash as u32
                    && (self.word == object.0.as_ptr() as u64
                        || matches!(&*self.key(), Key::Object(held) if held.same_key(object)))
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
    fn drop(&mut self) {
        if self.mark != 0 {
            drop(ManuallyDrop::into_inner(self.key().held()));
        }
    }
}

/// The entries of a table in the order they were added, those removed among them: the slot of each value, then its
/// [`Entry`]. A `Set`'s have no slot, and so take half the memory.
#[derive(Debug)]
#[repr(C)]
struct Listed {
    start: NonNull<u64>,
    length: usize,
    /// The bytes from one entry to the next.
    stride: usize,
    /// The entries there is room for.
    room: usize,
}

/// The value a `Set` has for each of its elements.
static UNUSED: Slot = [0; 2];

impl Listed {
    /// The words of an entry with a slot.
    const WHOLE: usize = (size_of::<Slot>() + size_of::<Entry>()) / WORD;

    fn new() -> Self {
        Self { start: NonNull::dangling(), length: 0, stride: Self::WHOLE * WORD, room: 0 }
    }

    /// Has no entry keep a slot, in a table that has none yet.
    fn drop_slots(&mut self) {
        if self.room == 0 {
            self.stride = size_of::<Entry>();
        }
    }

    fn has_slots(&self) -> bool {
        self.stride > size_of::<Entry>()
    }

    fn len(&self) -> usize {
        self.length
    }

    fn is_empty(&self) -> bool {
        self.length == 0
    }

    /// Where the entry at `place` starts, which is one there is room for.
    #[inline]
    fn at(&self, place: usize) -> NonNull<u8> {
        debug_assert!(place < self.room, "a table has room for each entry");
        // SAFETY: the place is in the room.
        unsafe { self.start.cast::<u8>().add(place * self.stride) }
    }

    /// The entry at a place below the length.
    #[inline]
    fn entry_at(&self, place: usize) -> NonNull<Entry> {
        assert!(place < self.length, "a table has an entry at each place");
        // SAFETY: the entry stands after its slot.
        unsafe { self.at(place).add(self.stride - size_of::<Entry>()) }.cast()
    }

    #[inline]
    fn entry(&self, place: usize) -> &Entry {
        // SAFETY: the entry was written, and the table is held.
        unsafe { self.entry_at(place).as_ref() }
    }

    #[inline]
    fn entry_mut(&mut self, place: usize) -> &mut Entry {
        // SAFETY: as above, and no other reads the table.
        unsafe { self.entry_at(place).as_mut() }
    }

    /// The value's slot of the entry at a place below the length.
    #[inline]
    fn value(&self, place: usize) -> &Slot {
        assert!(place < self.length, "a table has an entry at each place");
        if !self.has_slots() {
            return &UNUSED;
        }
        // SAFETY: the entry starts with its slot.
        unsafe { self.at(place).cast().as_ref() }
    }

    /// As [`Self::value`], of a table that has slots.
    #[inline]
    fn value_mut(&mut self, place: usize) -> &mut Slot {
        assert!(place < self.length && self.has_slots(), "a map has a value at each place");
        // SAFETY: the entry starts with its slot, and no other reads the table.
        unsafe { self.at(place).cast().as_mut() }
    }

    /// How many of the entries before the first that is there were removed.
    #[inline]
    fn passed(&self) -> usize {
        if self.length > 0 && self.entry(0).is_gone() { self.entry(0).word as usize } else { 0 }
    }

    /// The places of the entries that are there.
    fn places(&self) -> impl DoubleEndedIterator<Item = usize> {
        (self.passed()..self.length).filter(|&place| !self.entry(place).is_gone())
    }

    /// The key and the value of the entry at `place`, unless it was removed.
    #[inline]
    fn pair(&self, place: usize) -> Option<(KeyRef<'_>, &Slot)> {
        let entry = self.entry(place);

        (!entry.is_gone()).then(|| (entry.key(), self.value(place)))
    }

    /// Makes room for `room` entries in all.
    fn reserve(&mut self, room: usize) {
        if room <= self.room {
            return;
        }
        let words = self.stride / WORD;
        // SAFETY: the parts are a `Vec`'s, which go back into `self`. Its length counts no entry, as each is moved whole.
        let mut held = unsafe { Vec::from_raw_parts(self.start.as_ptr(), self.length * words, self.room * words) };
        held.reserve_exact(room * words - held.len());
        let mut held = ManuallyDrop::new(held);
        self.room = held.capacity() / words;
        // SAFETY: a `Vec`'s pointer is never null.
        self.start = unsafe { NonNull::new_unchecked(held.as_mut_ptr()) };
    }

    /// Adds an entry where there is room for one.
    #[inline]
    fn push(&mut self, entry: Entry, value: Slot) {
        assert!(self.length < self.room, "a table makes room before it adds");
        let place = self.length;
        self.length += 1;
        if self.has_slots() {
            // SAFETY: the place is in the room.
            unsafe { self.at(place).cast::<Slot>().write(value) };
        }
        // SAFETY: as above.
        unsafe { self.entry_at(place).write(entry) };
    }

    /// Takes the gaps out, whose keys and values are gone.
    fn close_gaps(&mut self) {
        let mut kept = 0;
        for place in 0..self.length {
            if self.entry(place).is_gone() {
                continue;
            }
            if kept < place {
                // SAFETY: both places are in the room, and the one moved to holds nothing.
                unsafe { self.at(kept).copy_from_nonoverlapping(self.at(place), self.stride) };
            }
            kept += 1;
        }
        self.length = kept;
    }
}

impl Clone for Listed {
    fn clone(&self) -> Self {
        let mut copy = Self { start: NonNull::dangling(), length: 0, ..*self };
        copy.room = 0;
        copy.reserve(self.room);
        for place in 0..self.length {
            copy.push(self.entry(place).clone(), *self.value(place));
        }

        copy
    }
}

impl Drop for Listed {
    fn drop(&mut self) {
        for place in 0..self.length {
            if self.entry(place).mark != 0 {
                // SAFETY: the entry is dropped once, as the table goes.
                unsafe { self.entry_at(place).drop_in_place() };
            }
        }
        let words = self.stride / WORD;
        // SAFETY: the parts are those `reserve` took from a `Vec`.
        drop(unsafe { Vec::from_raw_parts(self.start.as_ptr(), 0, self.room * words) });
    }
}

/// The place that ends a chain.
const END: u32 = u32::MAX;

/// The fewest entries a table that has one makes room for. Programs hold many tables of one or two.
const LEAST: usize = 2;

/// A `Map` or a `Set`: PHP's ordered hash table, laid out as Zend/zend_hash.c lays its own. It keeps its entries in the
/// order they were added, and leaves a gap where one was removed until it makes room again.
#[derive(Debug)]
#[repr(C)]
struct Entries {
    /// How many entries there are, which compiled code reads.
    length: usize,
    listed: Listed,
    /// The place in `listed` of the first entry of each chain, a power of two of them, and none in a table of [`FEW`].
    heads: Vec<u32>,
    /// Whether each value is a counted object, or the null of a `T?` of one.
    counted: bool,
    /// Whether each slot holds a PHP value of any type, whose own tag says whether it is counted.
    mixed: bool,
    /// Whether every bit of a hash picks its chain, as [`chain_of`] says.
    mixes: bool,
    /// The place of the key looked up last, which is mostly the next one written.
    recent: AtomicU32,
    /// The key PHP's `$array[] =` takes next.
    next: i64,
    /// The place in `listed` PHP's internal pointer stands at or before, or all of them once it passed the last.
    cursor: usize,
}

pub const KEYED: Layout = Layout {
    name: "Map and Set",
    offsets: &[
        offset_of!(Object<Entries>, header.holders),
        offset_of!(Object<Entries>, header.table),
        offset_of!(Object<Entries>, body.length),
        offset_of!(Object<Entries>, body.listed.start),
        offset_of!(Object<Entries>, body.listed.length),
        offset_of!(Object<Entries>, body.listed.stride),
    ],
    size: None,
};

/// The chain of `chains`, none or a power of two of them past one, that a hash is in. Its low bits say which, as PHP's
/// do, so the numbers most keys are, one after another, each have a chain of their own, side by side. Where keys end
/// alike the table `mixes`: it takes the top bits of the hash's product with 2^64 divided by the golden ratio, which
/// every bit of the hash reaches. It is Fibonacci hashing, as the Linux kernel's `hash_64` does it.
#[inline]
fn chain_of(hash: u64, chains: usize, mixes: bool) -> usize {
    if mixes {
        return hash.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_shr(chains.leading_zeros() + 1) as usize;
    }

    hash as usize & chains.wrapping_sub(1)
}

/// The most entries a table has room for that keeps no chains: each of its entries leads to the one before it.
const FEW: usize = 4;

/// How many chains a table with room for so many entries has. In a small one, whose chains take little memory, half of
/// them stay empty, so fewer keys share one.
const fn chains(room: usize) -> usize {
    match room {
        0..=FEW => 0,
        _ if room <= 1024 => room * 2,
        _ => room,
    }
}

/// Who looks for a text.
const FIND: u8 = 0;
const PUT: u8 = 1;
const GROUP: u8 = 2;

/// The steps along one chain from which a table mixes its keys' hashes.
const LONGEST: usize = 16;

impl Entries {
    /// What an entry keeps of its key's hash: an int as it is, and a `string`'s as its mark.
    #[inline]
    fn hash(key: &Key) -> u64 {
        match key {
            Key::Word(word) => word.cast_unsigned(),
            Key::Text(text) => Self::hash_of_text(text),
            Key::Object(object) => u64::from(object.key_hash() as u32 & (OBJECT_KEY - 1) | OBJECT_KEY),
        }
    }

    #[inline]
    fn hash_of_text(text: &Text) -> u64 {
        match **text {
            [byte] => Self::hash_of_byte(byte),
            _ => u64::from(text.key_hash() as u32 | TEXT_KEY | LONGER_KEY),
        }
    }

    /// The hash of the text of this one byte, which no other text has.
    #[inline(always)]
    fn hash_of_byte(byte: u8) -> u64 {
        u64::from(u32::from(byte) | TEXT_KEY)
    }

    /// The place of the text of this one byte.
    #[inline(always)]
    fn place_of_byte(&self, byte: u8) -> Option<usize> {
        let hash = Self::hash_of_byte(byte);

        self.look_for(hash, |entry| entry.mark == hash as u32).0
    }

    /// The chain a hash is in, when the table has any.
    #[inline]
    fn chain(&self, hash: u64) -> usize {
        chain_of(hash, self.heads.len(), self.mixes)
    }

    /// The place of the first entry in the chain of the hash, which is the last entry of a table with no chains.
    #[inline(always)]
    fn head(&self, hash: u64) -> u32 {
        self.heads.get(self.chain(hash)).copied().unwrap_or((self.listed.length as u32).wrapping_sub(1))
    }

    /// Has the chain of the hash start at the place.
    #[inline(always)]
    fn start_at(&mut self, hash: u64, place: u32) {
        let chain = self.chain(hash);
        if let Some(head) = self.heads.get_mut(chain) {
            *head = place;
        }
    }

    #[inline]
    fn place(&self, hash: u64, key: &Key) -> Option<usize> {
        self.look(hash, key).0
    }

    /// The place of the key, and how many entries of other keys stand before it in its chain.
    #[inline]
    fn look(&self, hash: u64, key: &Key) -> (Option<usize>, usize) {
        self.look_for(hash, |entry| entry.is(hash, key))
    }

    /// As [`Self::look`], of the entry that `is` says.
    #[inline(always)]
    fn look_for(&self, hash: u64, is: impl Fn(&Entry) -> bool) -> (Option<usize>, usize) {
        let mut steps = 0;
        let mut place = self.head(hash);
        // An entry takes a power of two of bytes, and shifting by it takes fewer steps than multiplying.
        let shift = self.listed.stride.trailing_zeros();
        // SAFETY: the first entry's slot, where it has one, is in the room.
        let first = unsafe { self.listed.start.cast::<u8>().add(self.listed.stride - size_of::<Entry>()) };
        while place != END {
            debug_assert!((place as usize) < self.listed.length, "a chain leads from entry to entry");
            // SAFETY: a chain holds places below the length alone, whose entries were written, and the table is held.
            let entry = unsafe { first.add((place as usize) << shift) };
            // SAFETY: as above.
            let entry = unsafe { entry.cast::<Entry>().as_ref() };
            if is(entry) {
                return (Some(place as usize), steps);
            }
            place = entry.next;
            steps += 1;
        }

        (None, steps)
    }

    /// The slot of the value at the place that a lookup found, or null where it found none.
    #[inline(always)]
    fn found(&self, place: Option<usize>) -> *const Slot {
        let Some(place) = place else {
            return std::ptr::null();
        };
        self.recent.store(place as u32, Ordering::Relaxed);
        if !self.listed.has_slots() {
            return &raw const UNUSED;
        }

        // SAFETY: a lookup gives a place below the length, and its entry starts with its slot.
        unsafe { self.listed.start.cast::<Slot>().add(place * 2) }.as_ptr()
    }

    /// Adds or replaces the key's value, and gives whether the key is new. The table takes the key and the value, and
    /// keeps neither where the key's own `==` or `hash()` threw.
    fn put(&mut self, key: Key, value: Slot) -> bool {
        let recent = self.recent.load(Ordering::Relaxed) as usize;
        let entry = (recent < self.listed.len()).then(|| self.listed.entry(recent)).filter(|entry| !entry.is_gone());
        let is_recent = |is: bool| is.then_some(recent);
        match key {
            Key::Word(word) => {
                let hash = word.cast_unsigned();
                let is = |entry: &Entry| entry.mark == 0 && entry.word == hash;
                let recent = is_recent(entry.is_some_and(is));
                let found = if recent.is_some() { (recent, 0) } else { self.look_for(hash, is) };

                self.put_at(found, hash, key, value)
            }
            Key::Text(text) => self.put_text(text, value),
            Key::Object(_) => {
                let hash = Self::hash(&key);
                let recent = is_recent(entry.is_some_and(|entry| entry.is(hash, &key)));
                let found = if recent.is_some() { (recent, 0) } else { self.look(hash, &key) };

                self.put_at(found, hash, key, value)
            }
        }
    }

    /// As [`Self::put`], of a key that is a `string`.
    fn put_text(&mut self, text: Text, value: Slot) -> bool {
        // The text itself is what was mostly looked up right before, and then nothing asks its hash.
        let recent = self.recent.load(Ordering::Relaxed) as usize;
        if recent < self.listed.len() && self.listed.entry(recent).holds(&text) && !self.listed.entry(recent).is_gone()
        {
            return self.put_at((Some(recent), 0), 0, Key::Text(text), value);
        }
        let (hash, found) = self.look_for_text::<PUT>(&text);

        self.put_at(found, hash, Key::Text(text), value)
    }

    /// The hash of the text, and as [`Self::look`], its place. What puts, what finds and what groups each have code
    /// of their own, with no call for each entry, and `FOR` tells them apart.
    #[inline(always)]
    fn look_for_text<const FOR: u8>(&self, text: &Text) -> (u64, (Option<usize>, usize)) {
        let length = text.len();
        if let [byte] = **text {
            let hash = Self::hash_of_byte(byte);

            return (hash, self.look_for(hash, |entry| entry.mark == hash as u32));
        }
        // Most keys are short, and their words say both the hash and whether an entry's are the same.
        if length <= UNKEPT {
            let words = text.words();
            let hash = u64::from(Text::short_hash(words, length) as u32 | TEXT_KEY | LONGER_KEY);
            let same = |held: &Text| held.len() == length && held.is_of(words);

            return (hash, self.look_for(hash, |entry| entry.is_text_where(hash, text, same)));
        }
        let hash = Self::hash_of_text(text);

        (hash, self.look_for(hash, |entry| entry.is_text(hash, text)))
    }

    /// As [`Self::put`], of a key that is a number, in a table whose entries `HAVE` slots or have none.
    #[inline(always)]
    fn put_word<const HAVE: bool>(&mut self, word: u64, value: Slot) -> bool {
        let start = self.listed.start.cast::<Entry>();
        let step = 1 + usize::from(HAVE);
        // SAFETY: the room is there for each place up to the length, and a slot is as large as an entry.
        let at = |place: usize| unsafe { start.add(place * step + step - 1) };
        // SAFETY: as above, and an entry starts with its slot.
        let slot = |place: usize| unsafe { start.add(place * step) }.cast::<Slot>();
        let read = |place: usize| {
            // SAFETY: each place below the length has an entry, after its slot.
            let entry = unsafe { at(place).as_ref() };

            (entry.mark == 0 && entry.word == word, entry.next)
        };
        let recent = self.recent.load(Ordering::Relaxed) as usize;
        let found = if recent < self.listed.length && matches!(read(recent), (true, next) if next != GONE) {
            Some(recent)
        } else {
            let mut place = self.head(word);
            let mut steps = 0;
            while place != END
                && let (false, next) = read(place as usize)
            {
                place = next;
                steps += 1;
            }
            if place == END && (steps >= LONGEST || self.listed.length == self.listed.room) {
                return self.put(Key::Word(word.cast_signed()), value);
            }

            (place != END).then_some(place as usize)
        };
        let Some(place) = found else {
            if word.cast_signed() >= self.next {
                self.next = word.cast_signed().saturating_add(1);
            }
            let (next, place) = (self.head(word), self.listed.length);
            if HAVE {
                // SAFETY: there is room for one more entry.
                unsafe { slot(place).write(value) };
            }
            // SAFETY: as above.
            unsafe { at(place).write(Entry { word, mark: 0, next }) };
            self.start_at(word, place as u32);
            self.listed.length = place + 1;
            self.length += 1;

            return true;
        };
        if HAVE && self.counted {
            return self.put(Key::Word(word.cast_signed()), value);
        }
        if HAVE {
            // SAFETY: as above, and no other reads the table.
            unsafe { slot(place).write(value) };
        }

        false
    }

    /// Writes the value where the key was found, or adds both.
    #[inline(always)]
    fn put_at(&mut self, (found, steps): (Option<usize>, usize), hash: u64, key: Key, value: Slot) -> bool {
        if matches!(key, Key::Object(_)) && crate::throw::pending() {
            if counts(self.counted, self.mixed, value) {
                release(value);
            }

            return false;
        }
        if let Some(place) = found {
            if !self.listed.has_slots() || crate::mixed::written_through(*self.listed.value(place), value) {
                return false;
            }
            let held = std::mem::replace(self.listed.value_mut(place), value);
            if counts(self.counted, self.mixed, held) {
                release(held);
            }

            return false;
        }
        if let Key::Word(word) = key {
            self.next = self.next.max(word.saturating_add(1));
        }
        if self.listed.len() == self.listed.room {
            self.make_room();
        } else if steps >= LONGEST && !self.mixes {
            self.mixes = true;
            self.chain_again();
        }
        let (next, place) = (self.head(hash), self.listed.len());
        self.listed.push(Entry::new(hash, key, next), value);
        self.start_at(hash, place as u32);
        self.length += 1;

        true
    }

    /// Takes the gaps out when they are more than one entry in 32, and else doubles the room, as
    /// `zend_hash_do_resize` does.
    #[cold]
    fn make_room(&mut self) {
        if self.listed.len() > self.length + (self.length >> 5) {
            self.cursor = self.listed.places().take_while(|&place| place < self.cursor).count();
            self.listed.close_gaps();
        } else {
            let room = (self.listed.room * 2).max(LEAST);
            self.heads.resize(chains(room), END);
            self.listed.reserve(room);
            if self.heads.is_empty() {
                return;
            }
        }
        self.chain_again();
    }

    /// Puts each entry in the chain its hash picks now.
    fn chain_again(&mut self) {
        self.heads.fill(END);
        let (chains, mixes) = (self.heads.len(), self.mixes);
        let mut last = END;
        for place in 0..self.listed.len() {
            let entry = self.listed.entry_mut(place);
            if !entry.is_gone() {
                let head = self.heads.get_mut(chain_of(entry.chained(), chains, mixes)).unwrap_or(&mut last);
                entry.next = std::mem::replace(head, place as u32);
            }
        }
    }

    fn remove(&mut self, key: &Key) -> bool {
        let hash = Self::hash(key);
        let (mut before, mut place) = (END, self.head(hash));
        while place != END {
            let entry = self.listed.entry(place as usize);
            if entry.is(hash, key) {
                let after = entry.next;
                if before == END {
                    self.start_at(hash, after);
                } else {
                    self.listed.entry_mut(before as usize).next = after;
                }
                self.drop_at(place as usize);

                return true;
            }
            (before, place) = (place, entry.next);
        }

        false
    }

    /// Leaves a gap where the entry was, and takes off the gaps that then end the list. What a `__destruct` of the value
    /// does with the table comes after that.
    fn drop_at(&mut self, place: usize) {
        let held = (!self.listed.entry(place).is_gone()).then(|| {
            self.length -= 1;

            (*self.listed.value(place), std::mem::replace(self.listed.entry_mut(place), Entry::gone()))
        });
        while !self.listed.is_empty() && self.listed.entry(self.listed.len() - 1).is_gone() {
            self.listed.length -= 1;
        }
        let mut passed = self.listed.passed();
        if place == passed && place < self.listed.len() {
            while self.listed.entry(passed).is_gone() {
                passed += 1;
            }
            self.listed.entry_mut(0).word = passed as u64;
        }
        if let Some((value, entry)) = held {
            drop(entry);
            if counts(self.counted, self.mixed, value) {
                release(value);
            }
        }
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
    for place in 0..entries.listed.len() {
        if entries.listed.entry(place).is_gone() {
            continue;
        }
        if counts(counted, mixed, *entries.listed.value(place)) {
            // SAFETY: the first word of a counted value's slot is its object or null.
            unsafe { each(entries.listed.value_mut(place).as_mut_ptr().cast::<*mut Header>(), context) };
        }
        let entry = entries.listed.entry_mut(place);
        if entry.holds_object() {
            // SAFETY: the word of an entry keyed by an object is that object.
            unsafe { each(std::ptr::from_mut(&mut entry.word).cast::<*mut Header>(), context) };
        }
    }
}

impl Clone for Entries {
    fn clone(&self) -> Self {
        if self.counted || self.mixed {
            for value in self.listed.places().map(|place| *self.listed.value(place)) {
                if counts(self.counted, self.mixed, value) {
                    retain(value);
                }
            }
        }

        Self {
            length: self.length,
            cursor: self.cursor,
            listed: self.listed.clone(),
            heads: self.heads.clone(),
            counted: self.counted,
            mixed: self.mixed,
            mixes: self.mixes,
            recent: AtomicU32::new(0),
            next: self.next,
        }
    }
}

impl Drop for Entries {
    fn drop(&mut self) {
        if self.counted || self.mixed {
            for value in self.listed.places().map(|place| *self.listed.value(place)) {
                if counts(self.counted, self.mixed, value) {
                    release(value);
                }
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

/// This thread's numbers of its objects, as `handles.c` lays them out and compiled code reads them.
#[repr(C)]
struct Handles {
    last: u32,
    count: u32,
    room: u32,
    back: *mut u32,
}

pub const HANDLES: Layout = Layout {
    name: "handles",
    offsets: &[
        offset_of!(Handles, last),
        offset_of!(Handles, count),
        offset_of!(Handles, room),
        offset_of!(Handles, back),
    ],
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
            handles.last += 1;

            handles.last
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

    /// Gives the number back, once the object dropped what it held, so an object it alone held gives its own first, as
    /// PHP frees one.
    fn give(&self) {
        let handle = self.handle.replace(0);
        if handle == 0 {
            return;
        }
        if self.flags.replace(0) & WATCHED != 0 {
            crate::classes::weak_map::sharp_weak_freed(handle);
        }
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
        let header = Header { holders: Cell::new(1), table: TableCell::new(&OWN) };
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
        let header = Header { holders: Cell::new(1), table: TableCell::new(&FIELDS) };
        let values = std::iter::repeat_with(|| Cell::new(Mixed::Null.into_slot())).take(fields).collect();
        // The class no program has, `u32::MAX`, marks an unset variable, which is no object of PHP's.
        let number = if class == u32::MAX { Number::none() } else { Number::take() };
        let object = Object { header, body: Fields { number, class, declared, values } };

        Self(NonNull::from(Box::leak(Box::new(object))).cast())
    }

    /// A new object that holds the properties the program gives it.
    pub(crate) fn dynamic() -> Self {
        let header = Header { holders: Cell::new(1), table: TableCell::new(&DYNAMIC) };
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
        if self.header().table.get().numbered & NUMBERED == 0 {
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
            listed: Listed::new(),
            heads: Vec::new(),
            counted,
            mixed: false,
            mixes: false,
            recent: AtomicU32::new(0),
            next: i64::MIN,
            cursor: 0,
        }))
    }

    /// The `Set` of at most `count` elements.
    fn of_elements(count: usize, elements: impl Iterator<Item = Key>) -> Self {
        let mut set = Self::new(false);
        let entries = set.own();
        entries.listed.drop_slots();
        if count > 0 {
            let room = count.min(ELEMENTS_AHEAD).next_power_of_two().max(LEAST);
            entries.heads = vec![END; chains(room)];
            entries.listed.reserve(room);
        }
        for element in elements {
            entries.put(element, UNUSED);
        }

        set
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
        let listed = &self.entries().listed;
        let mut places = listed.places();

        listed.pair(if last { places.next_back() } else { places.next() }?)
    }

    /// The first entry at or after `position`, and where it is.
    #[inline]
    pub(crate) fn entry_from(&self, position: usize) -> Option<(usize, KeyRef<'_>, &Slot)> {
        let listed = &self.entries().listed;

        (position.max(listed.passed())..listed.len())
            .find_map(|place| listed.pair(place).map(|(key, value)| (place, key, value)))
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

        (0..position.min(listed.len())).rev().find(|&place| !listed.entry(place).is_gone())
    }

    /// How many places the entries lie in, those removed among them.
    pub(crate) fn places(&self) -> usize {
        self.entries().listed.len()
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
        entries.recent.store(place as u32, Ordering::Relaxed);

        Some(entries.listed.value(place))
    }

    /// [`Keyed::find`], which looks at `place` first and leaves the key's place there. Tables of one shape, as the rows
    /// a query gives are, hold a key in the same place, and no hash is looked up there.
    #[inline(always)]
    pub(crate) fn find_near(&self, key: &Key, place: &mut usize) -> Option<&Slot> {
        let entries = self.entries();
        if *place < entries.listed.len()
            && let Some((held, value)) = entries.listed.pair(*place)
            && *held == *key
        {
            return Some(value);
        }
        *place = entries.place(Entries::hash(key), key)?;

        Some(entries.listed.value(*place))
    }

    /// The `Map<string, string>` of the entries, whose names all differ.
    #[must_use]
    pub fn of_strings(entries: impl ExactSizeIterator<Item = (Text, Text)>) -> Self {
        let mut table = Self::new(true);
        if entries.len() > 0 {
            table.fill(entries.map(|(name, value)| (Key::Text(name), [word_of_text(value), 0])));
        }

        table
    }

    /// Each entry of a `Map<string, string>`, read where it lies.
    pub(crate) fn borrowed_strings(&self) -> impl ExactSizeIterator<Item = (ManuallyDrop<Text>, ManuallyDrop<Text>)> {
        #[expect(clippy::needless_collect, reason = "the caller asks how many there are before it reads them")]
        let entries: Vec<_> = self
            .iter()
            .filter_map(|(key, value)| {
                let Key::Text(name) = &*key else {
                    return None;
                };
                // SAFETY: neither copy is ever dropped, so the table stays the holder of both.
                let name = ManuallyDrop::new(unsafe { std::ptr::read(name) });

                ManuallyDrop::into_inner(held(*value)).map(|value| (name, ManuallyDrop::new(Text(value))))
            })
            .collect();

        entries.into_iter()
    }

    /// The entries, in the order they were added.
    pub fn iter(&self) -> impl Iterator<Item = (KeyRef<'_>, &Slot)> {
        let listed = &self.entries().listed;

        (listed.passed()..listed.len()).filter_map(|place| listed.pair(place))
    }

    /// Makes room for `entries` in an empty table.
    pub(crate) fn reserve(&mut self, entries: usize) {
        if entries > 0 {
            let table = self.own();
            debug_assert!(table.listed.is_empty(), "only an empty table has no chain to build again");
            let room = entries.next_power_of_two().max(LEAST);
            table.heads = vec![END; chains(room)];
            table.listed.reserve(room);
        }
    }

    /// The value of the key, when the table has it. A table with other holders becomes a copy first.
    pub(crate) fn find_mut(&mut self, key: &Key) -> Option<&mut Slot> {
        let entries = self.own();
        let place = match key {
            Key::Text(text) => entries.look_for_text::<GROUP>(text).1.0?,
            Key::Word(_) | Key::Object(_) => entries.place(Entries::hash(key), key)?,
        };

        Some(entries.listed.value_mut(place))
    }

    /// Fills an empty table with entries whose keys all differ, at their whole size, so no key is looked up. The table
    /// takes the keys and the values.
    pub(crate) fn fill(&mut self, entries: impl ExactSizeIterator<Item = (Key, Slot)>) {
        let mut cyclic = false;
        let table = self.own();
        debug_assert!(table.listed.is_empty(), "only an empty table is filled");
        let room = entries.len().next_power_of_two().max(LEAST);
        table.heads = vec![END; chains(room)];
        table.listed.reserve(room);
        for (key, value) in entries {
            // Past the tag of a `string` come an array and an object.
            cyclic |= value[1] > COUNTED_TAG;
            if let Key::Word(word) = key {
                table.next = table.next.max(word.saturating_add(1));
            }
            let hash = Entries::hash(&key);
            let (next, place) = (table.head(hash), table.listed.len() as u32);
            table.listed.push(Entry::new(hash, key, next), value);
            table.start_at(hash, place);
        }
        table.length = table.listed.len();
        if table.mixed && cyclic {
            self.0.colour_as(&ENTRIES);
        }
    }

    /// A table that holds an array, an object or a shared value can be in a cycle from then on.
    pub(crate) fn colour(&self) {
        self.0.colour_as(&ENTRIES);
    }

    /// Adds an element of a `Set`, and gives whether it is new.
    pub fn put_element(&mut self, element: Key) -> bool {
        self.own().listed.drop_slots();

        self.put(element, UNUSED)
    }

    /// Adds or replaces the key's value, and gives whether the key is new.
    pub fn put(&mut self, key: Key, value: Slot) -> bool {
        let entries = self.own();
        // Past the tag of a `string` come an array and an object.
        let cyclic = entries.mixed && value[1] > COUNTED_TAG || matches!(key, Key::Object(_));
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

/// The word a slot holds a text as, which takes its holder.
fn word_of_text(text: Text) -> u64 {
    ManuallyDrop::new(text).0.0.as_ptr() as u64
}

/// The key a property's name is, without taking a holder of it.
pub(crate) fn name_key(name: &Text) -> ManuallyDrop<Key> {
    // SAFETY: the copy is never dropped, so the text keeps the holders it has.
    ManuallyDrop::new(Key::Text(unsafe { std::ptr::read(name) }))
}

/// What the word compiled code passes as a key is, where it is no number: a `string`'s pointer, or an object's.
const TEXT: u8 = 1;
const OBJECT: u8 = 2;

/// The key compiled code passes as one word, which `kind` says what it is of. The caller stays its holder.
fn borrowed(kind: u8, word: i64) -> ManuallyDrop<Key> {
    ManuallyDrop::new(owned(kind, word))
}

/// Whether the key, an object, is an enum's case, which is its one object, and so its own word.
fn is_case(key: i64) -> bool {
    // SAFETY: compiled code passes an object it holds.
    let object = unsafe { (key as *const Header).as_ref() };

    object.is_some_and(|object| object.table.get().keyed.is_none())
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
        if values.is_null() {
            table.put_element(owned(kind, key));
            continue;
        }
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
    if kind == OBJECT && is_case(key) {
        return sharp_table_find_word(table, key);
    }

    table.find(&borrowed(kind, key)).map_or(std::ptr::null(), std::ptr::from_ref)
}

/// [`sharp_table_find`] of a key that is a number.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_table_find_word(table: ManuallyDrop<Keyed>, key: i64) -> *const Slot {
    let entries = table.entries();
    let word = key.cast_unsigned();

    entries.found(entries.look_for(word, |entry| entry.mark == 0 && entry.word == word).0)
}

/// [`sharp_table_find`] of a key that is a `string`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_table_find_text(table: ManuallyDrop<Keyed>, key: ManuallyDrop<Text>) -> *const Slot {
    match **key {
        [byte] => table.entries().found(table.entries().place_of_byte(byte)),
        _ => find_longer(table, key),
    }
}

/// As [`sharp_table_find_text`], of a text that is not of one byte.
#[inline(never)]
extern "C" fn find_longer(table: ManuallyDrop<Keyed>, key: ManuallyDrop<Text>) -> *const Slot {
    let entries = table.entries();
    let (_, (found, _)) = entries.look_for_text::<FIND>(&key);

    entries.found(found)
}

/// As [`sharp_table_find_text`], of the character that a number is: its bytes, the first of them lowest, and how many
/// they are from bit 32 on.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_table_find_letter(table: ManuallyDrop<Keyed>, letter: i64) -> *const Slot {
    let byte = letter ^ (1 << 32);
    let entries = table.entries();
    let Ok(byte) = u8::try_from(byte) else {
        let bytes = word_bytes(letter.cast_unsigned() & 0xFFFF_FFFF);

        return find_letters(table, &bytes[..(letter >> 32) as usize]);
    };

    entries.found(entries.place_of_byte(byte))
}

/// As [`sharp_table_find_letter`], of a character that is not of one byte.
#[inline(never)]
fn find_letters(table: ManuallyDrop<Keyed>, letter: &[u8]) -> *const Slot {
    let key = Text::copied(letter);

    // SAFETY: the key lives until the table was looked through, and the copy is never dropped.
    find_longer(table, ManuallyDrop::new(unsafe { std::ptr::read(&raw const key) }))
}

/// Adds `value` to the list a table holds under `key`, in the table itself, or to a new one.
fn group<T>(table: &mut Keyed, key: &Key, value: T)
where
    T: Element + Clone,
{
    if let Some(slot) = table.find_mut(key) {
        // SAFETY: each value of the table is a `List<T>`, which is one pointer.
        let list = unsafe { &mut *std::ptr::from_mut(&mut slot[0]).cast::<List<T>>() };
        list.add(value);
        return;
    }
    // More of the group mostly follow.
    let mut group = Vec::with_capacity(4);
    group.push(value);
    let list = ManuallyDrop::new(List::new(group));
    table.put(key.clone(), [list.0.0.as_ptr() as u64, 0]);
}

/// The key compiled code passes as a number, and as a `string`, whose holder the caller stays.
fn word_key(word: i64) -> ManuallyDrop<Key> {
    ManuallyDrop::new(Key::Word(word))
}

fn text_key(text: ManuallyDrop<Text>) -> ManuallyDrop<Key> {
    ManuallyDrop::new(Key::Text(ManuallyDrop::into_inner(text)))
}

macro_rules! groups {
    ($($name:ident $key:ty, $read:ident, $given:ty, $value:expr;)*) => {
        $(
            #[doc = "`groupBy`'s one step, for a table of lists of these elements."]
            #[unsafe(no_mangle)]
            pub extern "C" fn $name(table: &mut Keyed, key: $key, value: $given) {
                group(table, &$read(key), $value(value));
            }
        )*
    };
}

/// A value of any type as compiled code passes it, whose holder the caller stays.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Passed(u64, u64);

groups! {
    sharp_table_group_word_word i64, word_key, i64, i64::from;
    sharp_table_group_word_byte i64, word_key, bool, bool::from;
    sharp_table_group_word_reference i64, word_key, ManuallyDrop<Reference>, |held: ManuallyDrop<Reference>| Reference::clone(&held);
    sharp_table_group_word_mixed i64, word_key, Passed, |held: Passed| Held::taking([held.0, held.1]);
    sharp_table_group_text_word ManuallyDrop<Text>, text_key, i64, i64::from;
    sharp_table_group_text_byte ManuallyDrop<Text>, text_key, bool, bool::from;
    sharp_table_group_text_reference ManuallyDrop<Text>, text_key, ManuallyDrop<Reference>, |held: ManuallyDrop<Reference>| Reference::clone(&held);
    sharp_table_group_text_mixed ManuallyDrop<Text>, text_key, Passed, |held: Passed| Held::taking([held.0, held.1]);
    sharp_table_group_word_two i64, word_key, &Wide<2>, |words: &Wide<2>| *words;
    sharp_table_group_word_three i64, word_key, &Wide<3>, |words: &Wide<3>| *words;
    sharp_table_group_word_four i64, word_key, &Wide<4>, |words: &Wide<4>| *words;
    sharp_table_group_text_two ManuallyDrop<Text>, text_key, &Wide<2>, |words: &Wide<2>| *words;
    sharp_table_group_text_three ManuallyDrop<Text>, text_key, &Wide<3>, |words: &Wide<3>| *words;
    sharp_table_group_text_four ManuallyDrop<Text>, text_key, &Wide<4>, |words: &Wide<4>| *words;
}

/// What a table holds in place of a value that was taken out, until the code that took it puts one back.
static TAKEN: LazyLock<usize> =
    LazyLock::new(|| std::ptr::from_ref::<Header>(Box::leak(Box::new(Header::lasting(&INLINE)))).expose_provenance());

/// Takes the counted value out from under the key, or gives null when the table has no such key.
fn take(table: &mut Keyed, key: &Key) -> Option<Reference> {
    let slot = table.find_mut(key)?;
    let taken = std::mem::replace(&mut slot[0], *TAKEN as u64);

    // SAFETY: the slot held one counted value, whose holder this now is.
    NonNull::new(std::ptr::with_exposed_provenance_mut(taken as usize)).map(|taken| unsafe { Reference::given(taken) })
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_table_take_word(table: &mut Keyed, key: i64) -> Option<Reference> {
    take(table, &word_key(key))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_table_take_text(table: &mut Keyed, key: ManuallyDrop<Text>) -> Option<Reference> {
    take(table, &text_key(key))
}

/// The most elements a `Set` has room for before it is known how many of a `List`'s are the same.
const ELEMENTS_AHEAD: usize = 64;

/// The `Set` of a `List`'s elements.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_set_of_words(elements: ManuallyDrop<List<i64>>) -> Keyed {
    let mut set = Keyed::of_elements(elements.len(), std::iter::empty());
    let entries = set.own();
    for element in elements.iter() {
        entries.put_word::<false>(element.cast_unsigned(), UNUSED);
    }

    set
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_set_of_texts(elements: ManuallyDrop<List<Text>>) -> Keyed {
    Keyed::of_elements(elements.len(), elements.iter().map(|element| Key::Text(element.clone())))
}

/// Adds or replaces a key of the table the slot holds, which takes the key and the value.
///
/// # Safety
///
/// `value` points at a slot, or is null for a `Set`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_table_put(table: &mut Keyed, key: i64, kind: u8, value: *const Slot) -> bool {
    let is_element = value.is_null();
    // SAFETY: the caller's contract above.
    let value = unsafe { slot(value, 0) };
    if kind == OBJECT && table.is_empty() && is_case(key) {
        // Objects lie so far apart that the low bits of where they are say little.
        table.own().mixes = true;
    }

    let key = owned(kind, key);
    if is_element { table.put_element(key) } else { table.put(key, value) }
}

/// As [`sharp_table_put`], of a key that is a number and a value that is not of any type.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_table_put_word(table: &mut Keyed, key: i64, value: &Slot) -> bool {
    let entries = table.own();
    debug_assert!(!entries.mixed, "compiled code puts a value of any type as one that may lead to others");
    if !entries.listed.has_slots() {
        return entries.put(Key::Word(key), *value);
    }

    entries.put_word::<true>(key.cast_unsigned(), *value)
}

/// As [`sharp_table_put`], of a key that is a `string`, whose holder the table becomes.
///
/// # Safety
///
/// `value` points at a slot, or is null for a `Set`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_table_put_text(table: &mut Keyed, key: Text, value: *const Slot) -> bool {
    let entries = table.own();
    if value.is_null() {
        entries.listed.drop_slots();
    }
    // SAFETY: the caller's contract above.
    let value = unsafe { slot(value, 0) };
    let cyclic = entries.mixed && value[1] > COUNTED_TAG;
    let is_new = entries.put_text(key, value);
    if cyclic {
        table.0.colour_as(&ENTRIES);
    }

    is_new
}

/// As [`sharp_table_put`], of an element that is a character, held as the number [`sharp_table_find_letter`] takes.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_set_put_letter(set: &mut Keyed, letter: i64) -> bool {
    if let Ok(byte) = u8::try_from(letter ^ (1 << 32))
        && set.entries().place_of_byte(byte).is_some()
    {
        return false;
    }
    let bytes = word_bytes(letter.cast_unsigned() & 0xFFFF_FFFF);

    // SAFETY: a set has no value.
    unsafe { sharp_table_put_text(set, Text::copied(&bytes[..(letter >> 32) as usize]), std::ptr::null()) }
}

/// As [`sharp_table_put`], of an element that is a number.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_set_put_word(table: &mut Keyed, element: i64) -> bool {
    let entries = table.own();
    entries.listed.drop_slots();
    if entries.listed.has_slots() {
        return entries.put(Key::Word(element), UNUSED);
    }

    entries.put_word::<false>(element.cast_unsigned(), UNUSED)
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
    if kind == TEXT {
        let keys = table.iter().filter_map(|(key, _)| match &*key {
            Key::Text(text) => Some(text.0.clone()),
            Key::Word(_) => None,
            Key::Object(_) => None,
        });

        return List::new(keys.collect::<Vec<_>>()).0;
    }
    let keys = table.iter().filter_map(|(key, _)| match &*key {
        Key::Word(word) => Some(*word),
        Key::Text(_) => None,
        Key::Object(object) => Some(ManuallyDrop::new(object.clone()).0.as_ptr() as i64),
    });
    // An object's key is its word too, and a `List` of them holds each, which a case needs no count for.
    List::new(keys.collect::<Vec<_>>()).0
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
    let values = table.iter().map(|(_, value)| *value);
    if table.entries().mixed {
        return List::new(values.map(Held::taking).collect::<Vec<_>>()).0;
    }
    if table.entries().counted {
        let values = values.filter_map(|value| {
            retain(value);
            ManuallyDrop::into_inner(held(value))
        });

        return List::new(values.collect::<Vec<_>>()).0;
    }
    if size == 1 {
        return List::new(values.map(|value| value[0] & 0xff != 0).collect::<Vec<_>>()).0;
    }

    List::new(values.map(|value| value[0].cast_signed()).collect::<Vec<_>>()).0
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
    use super::List;
    use super::Text;
    use super::digits;
    use super::sharp_text_join;
    use super::sharp_text_join_longer;

    #[test]
    fn copies_a_list_of_any_length() {
        for count in 0..80 {
            let words: Vec<i64> = (0..count).map(|word| word * 0x0101_0101_0101_0101).collect();
            let bytes: Vec<bool> = words.iter().map(|word| word % 3 == 0).collect();

            assert_eq!(*super::List::copy_of(&words), *words);
            assert_eq!(*super::List::copy_of(&bytes), *bytes);
        }
    }

    #[test]
    fn a_number_of_few_digits_is_written_as_rust_writes_it() {
        let ends = (0..19).flat_map(|power| (-1..=1).map(move |by| 10i64.pow(power) + by));
        let many = (0..200_000)
            .map(|at| at * 7_919)
            .chain((0..200_000).map(|at: i64| at.wrapping_mul(54_321_987_654_321).rem_euclid(10i64.pow(16))));
        for value in ends.chain(many).chain([i64::MAX]).flat_map(|value| [value, -value]).chain([i64::MIN]) {
            let written = value.to_string();
            let read =
                digits(value).map(|(bytes, count)| String::from_utf8_lossy(&bytes.to_le_bytes()[..count]).into_owned());
            assert_eq!(read, Some(written).filter(|written| written.len() <= 16), "{value}");
        }
    }

    #[test]
    fn a_joined_text_holds_its_parts_and_zeros_up_to_a_whole_word() {
        let parts = ["", "a", "é", "seven b", "eight by", "nine byte", "sixteen byte txt", "seventeen byte tx"]
            .map(|text| Text::copied(text.as_bytes()));
        let numbers = [0, 7, -7, 12_345_678, -12_345_678, 123_456_789_012_345, i64::MIN];
        for one in &parts {
            for other in &parts {
                for number in numbers {
                    let words = [one, other].map(|text| text.0.0.as_ptr() as u64);
                    let held = [words[0], number.cast_unsigned(), words[1]];
                    // SAFETY: the texts live on, and the second part is a number.
                    let joined = unsafe { sharp_text_join(held.as_ptr(), 3, 0b10) };
                    // SAFETY: as above.
                    let longer = unsafe { sharp_text_join_longer(held.as_ptr(), 3, 0b10) };
                    let written = [&**one, number.to_string().as_bytes(), &**other].concat();
                    assert_eq!((&*joined, &*longer), (&*written, &*written));
                    assert_eq!(joined.key_hash(), Text::copied(&written).key_hash());
                }
            }
        }
    }

    #[test]
    fn a_list_made_from_an_empty_one_that_others_hold_takes_every_element() {
        let empty = List::<i64>::new(Vec::new());
        let none = List::<Text>::new(Vec::new());
        for count in 0..12i64 {
            let (mut numbers, mut texts) = (empty.clone(), none.clone());
            for at in 0..count {
                numbers.add(at);
                texts.add(Text::copied(format!("a text of more than one word {at}").as_bytes()));
                assert_eq!(numbers.holders(), 1);
            }
            let (held, second) = (numbers.clone(), texts.clone());
            numbers.add(-1);
            texts.add(Text::copied(b""));
            assert!(held.iter().copied().eq(0..count));
            assert_eq!(second.len(), count as usize);
            assert!(numbers.iter().copied().eq((0..count).chain([-1])));
            assert!(texts.iter().zip(second.iter()).all(|(one, two)| **one == **two));
        }
        assert!(empty.is_empty() && none.is_empty());
    }

    #[test]
    fn a_table_of_few_entries_finds_each_key_while_others_come_and_go() {
        let mut turn = 1u64;
        for _ in 0..300 {
            let (mut table, mut held) = (Keyed::new(false), Vec::<(i64, u64)>::new());
            for _ in 0..40 {
                turn = turn.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(1);
                let (key, value) = ((turn >> 40) as i64 % 6, turn >> 50);
                let at = held.iter().position(|(one, _)| *one == key);
                if turn >> 63 == 0 {
                    assert_eq!(table.put(Key::Word(key), [value, 0]), at.is_none());
                    match at {
                        Some(at) => held[at].1 = value,
                        None => held.push((key, value)),
                    }
                } else {
                    assert_eq!(table.remove(&Key::Word(key)), at.is_some());
                    at.map(|at| held.remove(at));
                }
                let found = |key| table.find(&Key::Word(key)).map(|slot| slot[0]);
                assert!(
                    (0..6).all(|key| found(key) == held.iter().find(|(one, _)| *one == key).map(|(_, value)| *value))
                );
                let listed =
                    table.iter().map(|(key, slot)| (if let Key::Word(word) = *key { word } else { -1 }, slot[0]));
                assert!(listed.eq(held.iter().copied()));
            }
        }
    }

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
                while !entries.listed.entry(place as usize).is(hash, &key) {
                    place = entries.listed.entry(place as usize).next;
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
