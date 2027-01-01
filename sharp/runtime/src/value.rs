//! The values compiled code and a Rust function pass each other.
//!
//! Each is one pointer to a counted object that starts with the header compiled code writes, so a call copies no text and
//! no list, and counts its holders as compiled code does. A function takes each as a holder of its own, and gives one back.

#![expect(clippy::multiple_unsafe_ops_per_block, reason = "the reads and writes of one list are safe for one reason")]

use std::any::Any;
use std::any::TypeId;
use std::cell::Cell;
use std::ffi::c_void;
use std::marker::PhantomData;
use std::mem::ManuallyDrop;
use std::mem::needs_drop;
use std::mem::offset_of;
use std::ops::Deref;
use std::ops::DerefMut;
use std::ptr::NonNull;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::AtomicI64;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering;
use std::sync::atomic::fence;

use crate::any::boxed;
use crate::cycles::Each;
use crate::cycles::Visit;
use crate::cycles::sharp_cycle_forget;
use crate::cycles::sharp_cycle_root;
use crate::heap::sharp_allocate;
use crate::heap::sharp_free;
use crate::json::Described;
use crate::layout::Layout;
use crate::mixed::ARRAYS;
use crate::mixed::Mixed;
use crate::mixed::counted_slot;
use crate::parallel;
use crate::shared::SHARED;

pub(crate) use fields::FieldList;
pub use text::Chars;
pub use text::STRING;
pub use text::Text;
pub(crate) use text::push_int;
pub use text::sharp_text_append;
pub use text::sharp_text_compare;
pub use text::sharp_text_equals;
pub use text::sharp_text_int;
pub use text::sharp_text_join;
pub use text::sharp_text_join_onto;
pub use text::sharp_text_kinds;
pub use text::sharp_text_lines;

mod fields;
mod packed;
pub(crate) mod places;
mod text;

/// One holder in an object's first word, which counts those beside the first above what the collector keeps of the
/// object. So the last one to let go takes one from none, which the processor says itself. Compiled code counts by the
/// same.
const HOLDER: i64 = 1 << HOLDERS;

/// Where the count starts in the word.
const HOLDERS: u32 = 29;

/// The holders from which on an object is never freed: compiled code starts each such object at `1 << 62`.
const LASTING: i64 = (1 << 61) / HOLDER;

/// The bits of which the word of an object that is never freed has one, and no other object's has.
const LASTING_BITS: i64 = 0b11 << 61;

/// Where the word of an object that is never freed starts.
const KEPT: i64 = 1 << 62;

/// The bit of the word that says the collector holds the object as a root, so it is not kept twice.
const BUFFERED: i64 = 1;

/// The bits that say what a collection found of the object. No object has one while no collection runs.
const COLORS: i64 = 0b110;

/// The bit of the word that says the object is app state, which the threads of an app share, so no collection looks at
/// it.
const APP: i64 = 1 << 3;

/// Where the word says at which place the collector holds the root.
const PLACE: u32 = 4;

/// How many places the word can say.
pub(crate) const PLACES: usize = (HOLDER >> PLACE) as usize;

/// The start of every object, as compiled code lays it out.
#[repr(C)]
pub struct Header {
    pub(crate) holders: AtomicI64,
    /// An object of [`Tables`] stands on the table that says how the collector sees it now.
    pub(crate) table: Cell<&'static Table>,
}

/// How many holders an object's first word counts.
#[inline(always)]
const fn held_by(word: i64) -> i64 {
    (word >> HOLDERS) + 1
}

impl Header {
    /// The start of an object with one holder.
    pub(crate) const fn of(table: &'static Table) -> Self {
        Self { holders: AtomicI64::new(0), table: Cell::new(table) }
    }

    /// The first word, which a plain read and write change while no other thread holds the object.
    fn word(&self) -> i64 {
        self.holders.load(Ordering::Relaxed)
    }

    fn set_word(&self, word: i64) {
        self.holders.store(word, Ordering::Relaxed);
    }

    /// The count of holders. It loads with `Acquire`, so a holder that finds itself the only one sees every read the
    /// last other holder made before it let go.
    pub(crate) fn holders(&self) -> i64 {
        held_by(self.holders.load(Ordering::Acquire))
    }

    /// Where the collector holds the object as a root, if it does.
    pub(crate) fn buffered(&self) -> Option<usize> {
        let word = self.word();

        (word & BUFFERED != 0).then_some(((word & (HOLDER - 1)) >> PLACE) as usize)
    }

    /// Whether the object is app state.
    pub(crate) fn app(&self) -> bool {
        self.word() & APP != 0
    }

    /// Makes the object app state, and says whether it was not yet. What is never freed stays as it is, since no thread
    /// writes its count.
    pub(crate) fn share(&self) -> bool {
        let held = self.word();

        held < LASTING * HOLDER && held & APP == 0 && self.holders.fetch_or(APP, Ordering::Relaxed) & APP == 0
    }

    /// Makes the object app state that is never freed, and says whether it was not yet. Another thread may count its
    /// holders now, which the bits leave as they are.
    pub(crate) fn keep(&self) -> bool {
        self.word() & LASTING_BITS == 0 && self.holders.fetch_or(KEPT | APP, Ordering::Relaxed) & LASTING_BITS == 0
    }

    /// Says at which place the collector holds the object as a root, or that it does not.
    pub(crate) fn buffer(&self, place: Option<usize>) {
        let held = place.map_or(0, |place| ((place as i64) << PLACE) | BUFFERED);
        let with = |word: i64| word & !(HOLDER - 1) | word & (COLORS | APP) | held;
        if self.is_shared() {
            // Other threads may count its holders now, so the rest of the word alone changes.
            let _ = self.holders.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |word| Some(with(word)));
            return;
        }
        self.set_word(with(self.word()));
    }

    /// What the running collection found of the object, 0 for nothing.
    pub(crate) fn color(&self) -> i64 {
        self.word() & COLORS
    }

    /// Writes what the running collection found, one of the bits of [`COLORS`] or 0.
    pub(crate) fn set_color(&self, color: i64) {
        self.set_word(self.word() & !COLORS | color);
    }

    /// Whether another thread may count the object's holders now: one that answers a request shares app state alone, and
    /// one of a run what its caller holds. A text the source writes and a case say so too, which every thread reads.
    #[inline(always)]
    fn is_shared(&self) -> bool {
        parallel::threaded() && (self.word() & (APP | LASTING_BITS) != 0 || parallel::running())
    }

    /// Counts `holders` more, or fewer, and gives how many there are then.
    pub(crate) fn count(&self, holders: i64) -> i64 {
        if self.is_shared() {
            return self.count_among_threads(holders);
        }
        let counted = self.word() + holders * HOLDER;
        self.set_word(counted);

        held_by(counted)
    }

    /// [`Self::count`] of an object that threads may share. A text the source writes and a case are never
    /// freed, so no thread writes their counts, which every thread of a web program would do at once.
    #[cold]
    #[inline(never)]
    fn count_among_threads(&self, holders: i64) -> i64 {
        let held = held_by(self.word());
        if held >= LASTING {
            return held;
        }
        if holders > 0 {
            return held_by(self.holders.fetch_add(holders * HOLDER, Ordering::Relaxed)) + holders;
        }
        let left = held_by(self.holders.fetch_add(holders * HOLDER, Ordering::Release)) + holders;
        if left == 0 {
            // As in `release_among_threads`.
            fence(Ordering::Acquire);
        }

        left
    }

    /// Takes one holder away. Gives how many are left, and whether the collector may keep the object as a root. It looks
    /// at no app state, which another thread may have freed by now, so the word as it was says that.
    fn release(&self) -> (i64, bool) {
        if self.is_shared() {
            return self.release_among_threads();
        }
        let word = self.word() - HOLDER;
        self.set_word(word);

        (held_by(word), word & BUFFERED == 0)
    }

    /// [`Self::release`] where threads may share the object, as [`Self::count_among_threads`].
    #[cold]
    #[inline(never)]
    fn release_among_threads(&self) -> (i64, bool) {
        let held = held_by(self.word());
        if held >= LASTING {
            return (held, false);
        }
        let before = self.holders.fetch_sub(HOLDER, Ordering::Release);
        let left = held_by(before) - 1;
        if left == 0 {
            // What frees the object sees every write its other holders made.
            fence(Ordering::Acquire);
        }

        (left, before & (BUFFERED | APP) == 0)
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
    /// Visits what the object holds, where it takes part in no cycle and may become app state.
    pub(crate) holds: Option<Visit>,
}

impl Table {
    /// The table of the object that stands where a freed cycle held another.
    pub(crate) const NOTHING: Self = Self {
        free: Self::keep,
        visit: None,
        numbered: 0,
        json: None,
        keyed: None,
        value: 0,
        shared: Self::keep,
        holds: None,
    };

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
        offset_of!(Table, holds),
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
                holds: None,
            },
            colored: Table {
                free: Object::<T>::free,
                visit: Some(visit),
                numbered: 0,
                json: None,
                keyed: None,
                value: 0,
                shared: Object::<T>::free,
                holds: None,
            },
            buffered: Table {
                free: Object::<T>::free,
                visit: None,
                numbered: 0,
                json: None,
                keyed: None,
                value: 0,
                shared: Object::<T>::free,
                holds: None,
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

/// Whether an object with the table is one PHP counts in the runs of its own collector: an object it numbers, or one of
/// its arrays.
pub(crate) fn is_plain_php(table: &Table) -> bool {
    let tables = [&ENTRIES, &ARRAYS, &SHARED];

    table.numbered != 0
        || tables.iter().any(|tables| {
            std::ptr::eq(table, &raw const tables.green) || std::ptr::eq(table, &raw const tables.colored)
        })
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

    /// How many words of room the object has behind it, which [`Reference::with_room`] took.
    fn behind(&self) -> usize {
        0
    }
}

/// An object Rust makes: the header, then what it holds.
#[repr(C)]
struct Object<T> {
    header: Header,
    body: T,
}

impl<T: Body> Object<T> {
    const TABLE: &'static Table = &Self::OF;
    const OF: Table = Table {
        free: Self::free,
        visit: T::VISIT,
        numbered: 0,
        json: None,
        keyed: None,
        value: 0,
        shared: Self::free,
        holds: None,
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
        let object = object.cast::<Self>();
        // SAFETY: only `Reference` gives an object this table, and its last holder is gone.
        unsafe {
            let words = object.as_ref().body.behind();
            if words == 0 {
                return drop(Box::from_raw(object.as_ptr()));
            }
            object.drop_in_place();
            sharp_free(object.as_ptr().cast(), size_of::<Self>() + words * size_of::<u64>());
        }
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
            holds: None,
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
        Self::tabled(T::TABLES.map_or(Object::<T>::TABLE, |tables| &tables.green), body)
    }

    /// A new object that the table, which frees a `T`, is of.
    fn tabled<T>(table: &'static Table, body: T) -> Self {
        let header = Header::of(table);

        Self(NonNull::from(Box::leak(Box::new(Object { header, body }))).cast())
    }

    /// A new object with so many words of room behind it, whose body is made of where that room starts.
    pub(crate) fn with_room<T>(words: usize, body: impl FnOnce(NonNull<u64>) -> T) -> Self
    where
        T: Body,
    {
        let object = sharp_allocate(size_of::<Object<T>>() + words * size_of::<u64>()).cast::<Object<T>>();
        // SAFETY: the memory is new, and large enough for the object and the room.
        unsafe {
            let object = NonNull::new_unchecked(object);
            let body = body(object.add(1).cast());
            object.write(Object { header: Header::of(Object::<T>::TABLE), body });

            Self(object.cast())
        }
    }

    /// A new object of the built-in class the table is of.
    pub(crate) fn built_in<T>(table: &'static Table, held: T) -> Self
    where
        T: 'static,
    {
        let header = Header::of(table);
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
        let (left, may_root) = self.header().release();
        if left > 0 && may_root && self.header().table.get().visit.is_some() {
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

impl Clone for Reference {
    fn clone(&self) -> Self {
        self.header().count(1);

        Self(self.0)
    }
}

impl Drop for Reference {
    fn drop(&mut self) {
        let table = self.header().table.get();
        let (left, may_root) = self.header().release();
        if left == 0 {
            let free = if parallel::running() { table.shared } else { table.free };
            // SAFETY: the object's own table frees it, and no holder is left to read it.
            unsafe { free(self.0) };
        } else if may_root && left < LASTING && table.visit.is_some() {
            // SAFETY: the object is live, and its table can visit what it holds.
            unsafe { sharp_cycle_root(self.0) };
        }
    }
}

/// The parts of a `Vec` at fixed places, which compiled code reads the elements and the length from: what a `List`
/// object holds, the values of an array that is a list, and the entries of a table.
///
/// The first element leaves with no other moving: the start goes on past it, and `around` counts the places before it.
/// One that comes before the first takes the last of those places.
///
/// A few elements stand right behind the parts, in the object itself, until there are more than it has room for.
#[derive(Debug)]
#[repr(C)]
pub(crate) struct Elements<T> {
    start: NonNull<T>,
    length: usize,
    /// How many there is room for from the start on.
    capacity: u32,
    around: Around,
}

/// How many places a list skipped before its first element, and how many words of room its object has behind it.
#[derive(Debug, Clone, Copy)]
#[repr(transparent)]
pub(crate) struct Around(u32);

impl Around {
    const NOTHING: Self = Self::behind(0);
    /// The most places a list skips. Its elements move back to the start of their room before there are more.
    pub(crate) const MOST: usize = (1 << 24) - 1;

    /// Around a list that skipped none, with so many words behind it, 255 at most.
    pub(crate) const fn behind(words: usize) -> Self {
        Self((words as u32) << 24)
    }

    pub(crate) const fn words(self) -> usize {
        (self.0 >> 24) as usize
    }

    pub(crate) const fn skipped(self) -> usize {
        self.0 as usize & Self::MOST
    }

    /// The same object's, once the list skipped so many, [`Self::MOST`] at most.
    pub(crate) const fn past(self, skipped: usize) -> Self {
        Self((self.0 & !(Self::MOST as u32)) | skipped as u32)
    }
}

/// The number of places as a list holds it.
pub(crate) fn places(count: usize) -> u32 {
    let most = u32::MAX;

    u32::try_from(count).unwrap_or_else(|_| panic!("a List has room for {most} elements, and {count} were asked for"))
}

/// How many more a list of `length` elements asks room for, before an element comes to its start and moves all of them:
/// none where the `spare` places are enough for the next ones to move nothing.
pub(crate) fn wanted_ahead(length: usize, spare: usize) -> usize {
    if spare > length / 4 { 0 } else { (length / 2).max(4) }
}

/// The room for so many more that a list with `skipped` places before its elements asks for as it grows. Moving them
/// there again and again would take longer than the elements that left.
pub(crate) fn wanted(length: usize, skipped: usize, more: usize) -> usize {
    if skipped > 0 && skipped < length / 2 { more.max(length) } else { more }
}

pub const LIST: Layout = Layout {
    name: "List",
    offsets: &[
        offset_of!(Object<Elements<u64>>, header.holders),
        offset_of!(Object<Elements<u64>>, header.table),
        offset_of!(Object<Elements<u64>>, body.start),
        offset_of!(Object<Elements<u64>>, body.length),
        offset_of!(Object<Elements<u64>>, body.capacity),
        offset_of!(Object<Elements<u64>>, body.around),
    ],
    size: Some(size_of::<Object<Elements<u64>>>()),
};

impl<T> Elements<T> {
    pub(crate) fn new(elements: Vec<T>) -> Self {
        let mut elements = ManuallyDrop::new(elements);
        // SAFETY: a `Vec`'s pointer is never null.
        let start = unsafe { NonNull::new_unchecked(elements.as_mut_ptr()) };

        Self { start, length: elements.len(), capacity: places(elements.capacity()), around: Around::NOTHING }
    }

    /// No elements, with the words from `start` on as their room, which stand behind the object they are of.
    fn behind(start: NonNull<u64>, words: usize) -> Self {
        let capacity = places(words * size_of::<u64>() / size_of::<T>());

        Self { start: start.cast(), length: 0, capacity, around: Around::behind(words) }
    }

    /// Whether the elements stand in the room behind the object.
    fn is_behind(&self) -> bool {
        self.around.words() > 0 && std::ptr::eq(self.room().0.cast(), std::ptr::from_ref(self).wrapping_add(1))
    }

    /// Moves the elements to a room of their own, for as many as `capacity`.
    fn move_out(&mut self, capacity: usize) {
        let mut moved = Vec::with_capacity(capacity);
        // SAFETY: there is room for them, and they are the list's no more where they were.
        unsafe {
            std::ptr::copy_nonoverlapping(self.start.as_ptr(), moved.as_mut_ptr(), self.length);
            moved.set_len(self.length);
        }
        self.become_of(moved);
    }

    /// Has the list hold the elements in place of those it had, which are no longer its own.
    fn become_of(&mut self, elements: Vec<T>) {
        let mut held = Self::new(elements);
        held.around = Around::behind(self.around.words());
        std::mem::forget(std::mem::replace(self, held));
    }

    /// The elements there is room for.
    pub(crate) fn capacity(&self) -> usize {
        self.capacity as usize
    }

    /// Takes the first element out, which the list has.
    fn take_first(&mut self) -> T {
        // SAFETY: the list has an element there, which it does not hold from here on.
        let first = unsafe { self.start.read() };
        self.length -= 1;
        self.skip(1);

        first
    }

    /// Leaves so many more places before the elements, which start after them.
    fn skip(&mut self, count: usize) {
        let skipped = self.around.skipped() + count;
        if skipped > Around::MOST {
            let (room, capacity) = self.room();
            // SAFETY: the elements move to the start of the list's own room.
            unsafe {
                std::ptr::copy(self.start.add(count).as_ptr(), room, self.length);
                self.start = NonNull::new_unchecked(room);
            }
            self.capacity = places(capacity);
            self.around = self.around.past(0);
            return;
        }
        // SAFETY: the list has as many places there.
        self.start = unsafe { self.start.add(count) };
        self.capacity -= places(count);
        self.around = self.around.past(skipped);
    }

    /// Takes the element at `index` out, which the list has.
    pub(crate) fn take(&mut self, index: usize) -> T {
        if index == 0 {
            return self.take_first();
        }
        self.length -= 1;
        // SAFETY: the list has an element there, and those behind it take its place and the next ones.
        unsafe {
            let place = self.start.add(index);
            let taken = place.read();
            place.copy_from(place.add(1), self.length - index);

            taken
        }
    }

    /// Puts `element` before the first one.
    fn put_first(&mut self, element: T) {
        if self.around.skipped() == 0 {
            let more = wanted_ahead(self.length, self.capacity() - self.length);
            if more > 0 {
                self.change(|held| held.reserve(more));
            }
            let ahead = (self.capacity() - self.length).div_ceil(2).min(Around::MOST);
            // SAFETY: there is room for so many more.
            let start = unsafe { self.start.add(ahead) };
            // SAFETY: as above, and `T` moves as its bytes do.
            unsafe { self.start.copy_to(start, self.length) };
            self.start = start;
            self.capacity -= places(ahead);
            self.around = self.around.past(ahead);
        }
        // SAFETY: the list has a place before its start, which holds no element.
        self.start = unsafe { self.start.sub(1) };
        // SAFETY: as above.
        unsafe { self.start.write(element) };
        self.length += 1;
        self.capacity += 1;
        self.around = self.around.past(self.around.skipped() - 1);
    }

    /// Puts `element` before the one at `index`, or at the end.
    pub(crate) fn insert(&mut self, index: usize, element: T) {
        if index == 0 {
            return self.put_first(element);
        }
        assert!(index <= self.length, "an element comes into a list or behind its last one");
        if self.length == self.capacity() {
            self.grow();
        }
        // SAFETY: there is room for one more, and the elements from there on move by one place.
        unsafe {
            let place = self.start.add(index);
            place.copy_to(place.add(1), self.length - index);
            place.write(element);
        }
        self.length += 1;
    }

    /// Drops each element but the `length` from `start` on, which stay where they are.
    fn keep(&mut self, start: usize, length: usize) {
        let end = start + length;
        for (from, count) in [(0, start), (end, self.length - end)] {
            // SAFETY: these are elements the list has, and gives up here.
            unsafe { Self::let_go(self.start.add(from), count) };
        }
        self.length = length;
        self.skip(start);
    }

    /// Drops every element. Their room stays.
    fn clear(&mut self) {
        let count = std::mem::take(&mut self.length);
        // SAFETY: the list had as many, and has none now.
        unsafe { Self::let_go(self.start, count) };
    }

    /// Puts the elements in the order that names the place of each once.
    fn order(&mut self, order: Vec<usize>) {
        let mut ordered: Vec<T> = Vec::with_capacity(self.length);
        // SAFETY: each element moves out once, and then all of them move back.
        unsafe {
            ordered.extend(order.into_iter().map(|at| std::ptr::read(&raw const self[at])));
            std::ptr::copy_nonoverlapping(ordered.as_ptr(), self.start.as_ptr(), self.length);
            ordered.set_len(0);
        }
    }

    /// Drops the `count` elements from `first` on.
    ///
    /// # Safety
    ///
    /// The caller gives them up.
    unsafe fn let_go(first: NonNull<T>, count: usize) {
        // A loop that takes each element out leaves null, which an `Option` of a reference is where it is none.
        if needs_drop::<T>() && size_of::<Option<T>>() == size_of::<T>() {
            // SAFETY: an element that takes no more room as an `Option` is one that holds something.
            unsafe { NonNull::slice_from_raw_parts(first.cast::<Option<T>>(), count).drop_in_place() };
        } else if needs_drop::<T>() {
            // SAFETY: the caller's contract above.
            unsafe { NonNull::slice_from_raw_parts(first, count).drop_in_place() };
        }
    }

    /// Where the room of the list starts, and how many elements there is room for from there on.
    fn room(&self) -> (*mut T, usize) {
        let skipped = self.around.skipped();

        // SAFETY: the list has so many places before its start.
        (unsafe { self.start.sub(skipped) }.as_ptr(), self.capacity() + skipped)
    }

    /// Changes the elements as a `Vec`'s.
    pub(crate) fn change<R>(&mut self, change: impl FnOnce(&mut Vec<T>) -> R) -> R {
        if self.is_behind() {
            self.move_out(self.length * 2);
        }
        let (room, capacity) = self.room();
        if self.around.skipped() > 0 {
            // SAFETY: the elements move to the start of the list's own room.
            unsafe { std::ptr::copy(self.start.as_ptr(), room, self.length) };
        }
        // SAFETY: the parts are a `Vec`'s, which go back into `self` once it has changed. `change` unwinds only out of a
        // process that ends, as no runtime function returns from a panic.
        let mut held = unsafe { Vec::from_raw_parts(room, self.length, capacity) };
        let given = change(&mut held);
        self.become_of(held);

        given
    }

    /// Adds `element` at the end.
    #[inline]
    pub(crate) fn push(&mut self, element: T) {
        if self.length == self.capacity() {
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
        self.reserve(1);
    }

    /// Has the elements stand at the start of their room, where enough were taken out before them to make room for `more`.
    fn shift(&mut self, more: usize) -> bool {
        let skipped = self.around.skipped();
        // As many places are won as elements move, or half as many.
        if skipped < more || skipped * 2 < self.length {
            return false;
        }
        let (room, capacity) = self.room();
        // SAFETY: the elements move to the start of the list's own room.
        unsafe {
            std::ptr::copy(self.start.as_ptr(), room, self.length);
            self.start = NonNull::new_unchecked(room);
        }
        self.capacity = places(capacity);
        self.around = self.around.past(0);

        true
    }

    /// Makes room for as many more elements, and at least for twice as many as there was room for.
    fn reserve(&mut self, more: usize) {
        if self.is_behind() {
            if self.shift(more) {
                return;
            }
            return self.move_out((self.length + more).max(self.length * 2));
        }
        let more = wanted(self.length, self.around.skipped(), more);
        self.change(|held| held.reserve(more));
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
    fn behind(&self) -> usize {
        self.around.words()
    }

    // A list of numbers holds no object, so losing a holder never makes it one to look at.
    const VISIT: Option<Visit> = if needs_drop::<T>() { Some(visit_elements::<T>) } else { None };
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
        // SAFETY: the list holds each of its elements.
        unsafe { Self::let_go(self.start, self.length) };
        if self.is_behind() {
            return;
        }
        let (room, capacity) = self.room();
        // SAFETY: the parts are those `new` took from a `Vec`, whose elements were dropped.
        drop(unsafe { Vec::from_raw_parts(room, 0, capacity) });
    }
}

/// The most words of elements that a list keeps in its own object.
const BEHIND: usize = 8;

/// The most of them that a list which grows out of its object takes a larger object for. One with more grows on alone.
const GROWN_BEHIND: usize = 32;

/// The most words of elements that a list keeps in its own object where the source writes them. LLVM knows where the
/// elements of a list are that has them apart, and one the source writes with more is seldom one of many.
const WRITTEN: usize = 4;

/// A `List<T>`. A function takes it for the one `T` the compiler knows, so no element is tested while it runs.
#[repr(transparent)]
#[derive(Debug)]
pub struct List<T>(Reference, PhantomData<T>);

impl<T: 'static> List<T> {
    /// The most bytes a list takes for what a loop is about to add. Room that is never filled takes no memory, but counts
    /// as held, and the loop may end long before it added as many.
    const MOST: usize = 32 * 1024 * 1024;

    /// How many elements a list that starts to grow has room for.
    const FEW: usize = if size_of::<T>() == 1 { 8 } else { 4 };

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

    /// The elements, to write in their places.
    pub(crate) fn written(&mut self) -> &mut [T]
    where
        T: Clone,
    {
        self.own()
    }

    /// What the object holds, once no other holder reads it: a list with other holders becomes a copy first.
    fn own(&mut self) -> &mut Elements<T>
    where
        T: Clone,
    {
        if self.holders() > 1 {
            let copy = Self::with_copies(self, self.len().max(Self::FEW));
            // As `Reference::own`.
            if self.0.header().app() {
                copy.0.header().share();
            }
            drop(std::mem::replace(self, copy));
        }

        self.alone()
    }

    /// What the object holds, of which this is the one holder.
    #[inline(always)]
    fn alone(&mut self) -> &mut Elements<T> {
        // SAFETY: a `List<T>` refers to an object whose body is `Elements<T>`, which no other holder reads.
        unsafe { &mut self.0.0.cast::<Object<Elements<T>>>().as_mut().body }
    }

    /// A list of no elements with so many words of room in its own object.
    fn empty_with(words: usize) -> Self {
        Self(Reference::with_room(words, |start| Elements::<T>::behind(start, words)), PhantomData)
    }

    /// The list of copies of the elements, with room for as many as `room`: in its own object where that is enough.
    fn with_copies(elements: &[T], room: usize) -> Self
    where
        T: Clone,
    {
        let words = (room * size_of::<T>()).div_ceil(size_of::<u64>());
        if words == 0 || words > BEHIND {
            let mut copies = Vec::with_capacity(room);
            copies.extend_from_slice(elements);

            return Self::new(copies);
        }
        let held = |start: NonNull<u64>| {
            let mut held = Elements::<T>::behind(start, words);
            for (at, element) in elements.iter().enumerate() {
                // SAFETY: there is room for `room` elements, of which these are the first.
                unsafe { held.start.add(at).write(element.clone()) };
            }
            held.length = elements.len();

            held
        };

        Self(Reference::with_room(words, held), PhantomData)
    }

    /// Makes room for as many elements as the caller is about to add, where nobody else holds the list.
    fn expect(self, more: i64) -> Self {
        let more = usize::try_from(more).unwrap_or(0);
        if more == 0 || more > Self::MOST / size_of::<T>().max(1) || self.holders() > 1 {
            return self;
        }
        let mut list = self;
        let elements = list.alone();
        // One that has elements may be added to again and again, so it at least doubles.
        if elements.capacity() == 0 {
            elements.change(|held| held.reserve_exact(more));
            return list;
        }

        list.roomier(more)
    }

    /// The list, which nobody else holds, with room for `more` elements: in a larger object where they are few.
    fn roomier(mut self, more: usize) -> Self {
        let elements = self.alone();
        if elements.capacity() - elements.length >= more {
            return self;
        }
        let capacity = (elements.length + more).max(elements.length * 2);
        let words = (capacity * size_of::<T>()).div_ceil(size_of::<u64>());
        if words > GROWN_BEHIND || !elements.is_behind() || elements.shift(more) {
            elements.reserve(more);
            return self;
        }
        let mut larger = Self::empty_with(words);
        let to = larger.alone();
        // SAFETY: there is room for the elements, which are the old object's no more.
        unsafe { std::ptr::copy_nonoverlapping(elements.start.as_ptr(), to.start.as_ptr(), elements.length) };
        to.length = std::mem::take(&mut elements.length);

        larger
    }

    /// A list of no elements with room for as many as the caller is about to add, unless they take too much. The room is
    /// never the object's own, whose address no other place knows then, so LLVM can tell the elements from all others.
    fn roomy(room: i64) -> Self {
        let most = Self::MOST / size_of::<T>().max(1);
        let room = usize::try_from(room).ok().filter(|room| (1..=most).contains(room));

        Self::new(Vec::with_capacity(room.unwrap_or(0)))
    }

    /// The `length` elements from `start` on: the list itself where nobody else holds it and they are most of it.
    pub(crate) fn run(mut self, start: usize, length: usize) -> Self
    where
        T: Clone,
    {
        if self.holders() > 1 || length < self.own().capacity() / 2 {
            return Self::with_copies(&self[start..start + length], length);
        }
        self.own().keep(start, length);

        self
    }

    /// The list with the elements of `more` after its own: a new one where another holds this one.
    fn followed(mut self, more: &Self) -> Self
    where
        T: Clone,
    {
        if self.holders() > 1 {
            return Self::new([&*self, &**more].concat());
        }
        self.change(|held| held.extend_from_slice(more));

        self
    }

    /// Puts `element` before the one at `index`, or at the end. A list with other holders becomes a copy first.
    pub(crate) fn insert(&mut self, index: usize, element: T)
    where
        T: Clone,
    {
        self.own().insert(index, element);
    }

    /// Takes the element at `index` out, which the list has. A list with other holders becomes a copy first.
    pub(crate) fn take(&mut self, index: usize) -> T
    where
        T: Clone,
    {
        self.own().take(index)
    }

    /// Drops every element.
    pub(crate) fn clear(&mut self)
    where
        T: Clone,
    {
        self.own().clear();
    }

    /// The list with one holder and room for one more element: a copy of one with other holders.
    fn with_room(self) -> Self
    where
        T: Clone,
    {
        if self.holders() > 1 {
            if self.is_empty() {
                return Self::empty_with((Self::FEW * size_of::<T>()).div_ceil(size_of::<u64>()));
            }
            return Self::with_copies(&self, self.len() + self.len().max(Self::FEW));
        }

        self.roomier(1)
    }

    /// The elements by `order`, which says where each stood.
    pub(crate) fn ordered(mut self, order: Vec<usize>) -> Self
    where
        T: Clone,
    {
        if self.holders() > 1 {
            return Self::new(order.into_iter().map(|at| self[at].clone()).collect());
        }
        self.own().order(order);

        self
    }

    /// Adds `element` at the end. A list with other holders becomes a copy first, which they don't see change.
    pub fn add(&mut self, element: T)
    where
        T: Clone,
    {
        self.own().push(element);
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

impl<T: 'static> List<T> {
    /// The list of the `count` elements at `values`, copied as one piece of memory: a program that writes a few of them
    /// takes this in, and knows them and their number then.
    ///
    /// # Safety
    ///
    /// `values` points at `count` elements, which the caller gives up.
    unsafe fn copied(values: *const T, count: usize) -> Self {
        let words = (count * size_of::<T>()).div_ceil(size_of::<u64>());
        if (1..=WRITTEN).contains(&words) {
            let held = |start: NonNull<u64>| {
                let mut held = Elements::<T>::behind(start, words);
                // SAFETY: there is room for `count` elements, and the caller's contract is above.
                unsafe { std::ptr::copy_nonoverlapping(values, held.start.as_ptr(), count) };
                held.length = count;

                held
            };

            return Self(Reference::with_room(words, held), PhantomData);
        }
        let mut elements = Vec::with_capacity(count);
        // SAFETY: there is room for `count` elements, and the caller's contract is above.
        unsafe { std::ptr::copy_nonoverlapping(values, elements.as_mut_ptr(), count) };
        // SAFETY: the elements were just written.
        unsafe { elements.set_len(count) };

        Self::new(elements)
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
    unsafe { List::copied(values, count) }
}

/// The `List<bool>` of the `count` values at `values`.
///
/// # Safety
///
/// `values` points at `count` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_list_bytes(values: *const bool, count: usize) -> List<bool> {
    // SAFETY: the caller's contract above.
    unsafe { List::copied(values, count) }
}

/// The `List` of the `count` values at `values`, each an `int` from 0 to 255.
///
/// # Safety
///
/// `values` points at `count` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_list_small(values: *const u8, count: usize) -> List<u8> {
    // SAFETY: the caller's contract above.
    unsafe { List::copied(values, count) }
}

/// The `List` of the `count` values at `values`, each an `int` that 32 bits hold.
///
/// # Safety
///
/// `values` points at `count` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_list_halves(values: *const i32, count: usize) -> List<i32> {
    // SAFETY: the caller's contract above.
    unsafe { List::copied(values, count) }
}

/// The `List` of the `count` objects at `values`, whose holder it becomes.
///
/// # Safety
///
/// `values` points at `count` references, which the caller gives up.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_list_references(values: *const Reference, count: usize) -> List<Reference> {
    // SAFETY: the caller gives each reference up, so the list alone drops it.
    unsafe { List::copied(values, count) }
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

impl From<Mixed> for Held {
    fn from(value: Mixed) -> Self {
        Self(value.into_slot())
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
    left.followed(&right)
}

/// Takes every value out of the list the slot holds.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_clear_mixed(list: &mut List<Held>) {
    list.change(Vec::clear);
}

/// Adds each value of `more` to the list the slot holds, which holds each one too.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_extend_mixed(list: &mut List<Held>, more: ManuallyDrop<List<Held>>) {
    list.change(|values| values.extend_from_slice(&more));
}

/// A run of the values of a `List` of values of any type, in a new `List`. The compiled code checks the range.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_slice_mixed(values: List<Held>, start: usize, length: usize) -> List<Held> {
    values.run(start, length)
}

/// Takes the value at an index the list the slot holds has out of it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_remove_at_mixed(list: &mut List<Held>, index: usize) -> bool {
    drop(list.take(index));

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
    left.followed(&right)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_join_bytes(left: List<bool>, right: List<bool>) -> List<bool> {
    left.followed(&right)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_join_small(left: List<u8>, right: List<u8>) -> List<u8> {
    left.followed(&right)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_join_halves(left: List<i32>, right: List<i32>) -> List<i32> {
    left.followed(&right)
}

/// The `List` of the objects of `left`, then of `right`, which holds each one too.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_join_references(left: List<Reference>, right: List<Reference>) -> List<Reference> {
    left.followed(&right)
}

/// The functions that make a list one compiled code writes in place: `list` itself with one holder, else a copy, the same
/// with room for one more element, one that makes room in `list` for what a loop is about to add, and a new list that has
/// that room.
macro_rules! changes {
    ($($element:ty: $own:ident $grow:ident $expect:ident $roomy:ident,)*) => {
        $(
            #[unsafe(no_mangle)]
            pub extern "C" fn $expect(list: Option<List<$element>>, more: i64) -> Option<List<$element>> {
                list.map(|list| list.expect(more))
            }

            #[unsafe(no_mangle)]
            pub extern "C" fn $roomy(room: i64) -> List<$element> {
                List::roomy(room)
            }

            #[cold]
            #[inline(never)]
            #[unsafe(no_mangle)]
            pub extern "C" fn $own(mut list: List<$element>) -> List<$element> {
                list.own();

                list
            }

            #[cold]
            #[unsafe(no_mangle)]
            pub extern "C" fn $grow(list: List<$element>) -> List<$element> {
                list.with_room()
            }
        )*
    };
}

changes! {
    i64: sharp_list_own_words sharp_list_grow_words sharp_list_expect_words sharp_list_roomy_words,
    bool: sharp_list_own_bytes sharp_list_grow_bytes sharp_list_expect_bytes sharp_list_roomy_bytes,
    u8: sharp_list_own_small sharp_list_grow_small sharp_list_expect_small sharp_list_roomy_small,
    i32: sharp_list_own_halves sharp_list_grow_halves sharp_list_expect_halves sharp_list_roomy_halves,
    Reference: sharp_list_own_references sharp_list_grow_references
        sharp_list_expect_references sharp_list_roomy_references,
    Held: sharp_list_own_mixed sharp_list_grow_mixed sharp_list_expect_mixed sharp_list_roomy_mixed,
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
            (Key::Text(left), Key::Text(right)) => left.0.0 == right.0.0 || left.same(right),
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

    /// Whether the entry's key is `key`, whose hash is `hash`.
    #[inline]
    fn is(&self, hash: u64, key: &Key) -> bool {
        match key {
            Key::Word(word) => self.mark == 0 && self.word == word.cast_unsigned(),
            Key::Text(text) => {
                self.mark == ((hash as u32) | TEXT_KEY)
                    && (self.word == text.0.0.as_ptr() as u64
                        || matches!(&*self.key(), Key::Text(held) if held.same(text)))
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
    fn drop(&mut self) {
        if self.mark != 0 {
            drop(ManuallyDrop::into_inner(self.key().held()));
        }
    }
}

/// The place that ends a chain.
const END: u32 = u32::MAX;

/// The most entries a table has no chains for. A key is looked for among so few faster than a chain is made for it.
const FEW: usize = 8;

/// A `Map` or a `Set`: PHP's ordered hash table, laid out as Zend/zend_hash.c lays its own. It keeps its entries in the
/// order they were added, and leaves a gap where one was removed until it makes room again.
#[derive(Debug)]
#[repr(C)]
struct Entries {
    /// How many entries there are, which compiled code reads.
    length: usize,
    listed: Elements<Entry>,
    /// The place in `listed` of the first entry of each chain, a power of two of them, and none while the table had
    /// [`FEW`] entries at most.
    heads: Vec<u32>,
    /// Whether each value is a counted object, or the null of a `T?` of one.
    counted: bool,
    /// Whether each slot holds a PHP value of any type, whose own tag says whether it is counted.
    mixed: bool,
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
    ],
    size: None,
};

pub const ENTRY: Layout = Layout {
    name: "Map's entry",
    offsets: &[offset_of!(Entry, value), offset_of!(Entry, word), offset_of!(Entry, mark), offset_of!(Entry, next)],
    size: Some(size_of::<Entry>()),
};

/// The chain of `chains`, none or a power of two of them past one, that a hash is in: the top bits of its product with
/// 2^64 divided by the golden ratio, which every bit of the hash reaches. It is Fibonacci hashing, as the Linux kernel's
/// `hash_64` does it.
#[inline]
fn chain_of(hash: u64, chains: usize) -> usize {
    hash.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_shr(chains.leading_zeros() + 1) as usize
}

/// How many chains a table with room for as many entries has. In a large one each chain start is read from far away, so
/// it has two for each entry, and few chains are longer than one.
#[inline]
const fn heads_of(room: usize) -> usize {
    if room < 64 { room } else { room * 2 }
}

/// How many entries a table with as many chains has room for.
#[inline]
const fn room_of(heads: usize) -> usize {
    match heads {
        0 => FEW,
        1..128 => heads,
        _ => heads / 2,
    }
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

    #[inline]
    fn place(&self, hash: u64, key: &Key) -> Option<usize> {
        if self.heads.is_empty() {
            return self.listed.iter().position(|entry| !entry.is_gone() && entry.is(hash, key));
        }
        let mut place = self.heads[self.chain(hash)];
        while place != END {
            let entry = &self.listed[place as usize];
            if entry.is(hash, key) {
                return Some(place as usize);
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
        if let Key::Word(word) = key {
            self.next = self.next.max(word.saturating_add(1));
        }
        if self.listed.len() == room_of(self.heads.len()) {
            self.make_room();
        }
        self.add(hash, key, value);
        self.length += 1;

        true
    }

    /// Makes room in an empty table for as many entries.
    fn chain_for(&mut self, entries: usize) {
        if entries <= FEW {
            self.listed.change(|listed| listed.reserve_exact(entries));
            return;
        }
        let room = entries.next_power_of_two();
        self.heads = vec![END; heads_of(room)];
        self.listed.change(|listed| listed.reserve_exact(room));
    }

    /// Lists an entry whose key no other has, in its chain where the table has any.
    #[inline]
    fn add(&mut self, hash: u64, key: Key, value: Slot) {
        let chain = self.chain(hash);
        let place = self.listed.len() as u32;
        let next = self.heads.get_mut(chain).map_or(END, |head| std::mem::replace(head, place));
        self.listed.push(Entry::new(hash, key, value, next));
    }

    /// Takes the gaps out when they are more than one entry in 32, and else doubles the room, as
    /// `zend_hash_do_resize` does.
    #[cold]
    fn make_room(&mut self) {
        if self.listed.len() > self.length + (self.length >> 5) {
            let passed = self.listed.iter().take(self.cursor);
            self.cursor = passed.filter(|entry| !entry.is_gone()).count();
            self.listed.change(|listed| listed.retain(|entry| !entry.is_gone()));
        } else {
            let room = room_of(self.heads.len()) * 2;
            self.heads.resize(heads_of(room), END);
            self.listed.change(|listed| listed.reserve_exact(room - listed.len()));
        }
        if self.heads.is_empty() {
            return;
        }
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
            let place = self.place(hash, key);
            if let Some(place) = place {
                self.drop_at(place);
            }

            return place.is_some();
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
    holds: None,
};

static FIELDS: Table = Table {
    free: free_fields,
    visit: Some(visit_fields),
    numbered: 1,
    json: None,
    keyed: None,
    value: 0,
    shared: free_fields,
    holds: None,
};

/// Frees an object of `Fields` that has no holder, unless its `__destruct` gives it one.
unsafe extern "C" fn free_fields(object: NonNull<Header>) {
    // SAFETY: the object is live, and this is what frees it.
    if !unsafe { crate::destructors::destruct(object) } {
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
    holds: None,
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
        let header = Header::of(&OWN);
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
            unsafe { crate::destructors::destruct(self.0) };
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
        let header = Header::of(&FIELDS);
        let values = std::iter::repeat_with(|| Cell::new(Mixed::Null.into_slot())).take(fields).collect();
        // The class no program has, `u32::MAX`, marks an unset variable, which is no object of PHP's.
        let number = if class == u32::MAX { Number::none() } else { Number::take() };
        let object = Object { header, body: Fields { number, class, declared, values } };

        Self(NonNull::from(Box::leak(Box::new(object))).cast())
    }

    /// A new object that holds the properties the program gives it.
    pub(crate) fn dynamic() -> Self {
        let header = Header::of(&DYNAMIC);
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
        let mut entries = self.entries().listed.iter().filter_map(Entry::pair);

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

    /// The value of the key in a `Map<string, string>`, held once more.
    pub(crate) fn string(&self, key: &Key) -> Option<Text> {
        let value = *self.find(key)?;
        retain(value);

        ManuallyDrop::into_inner(held(value)).map(Text)
    }

    /// The entries, in the order they were added.
    pub fn iter(&self) -> impl Iterator<Item = (KeyRef<'_>, &Slot)> {
        self.entries().listed.iter().filter_map(Entry::pair)
    }

    /// Makes room for `entries` in an empty table.
    pub(crate) fn reserve(&mut self, entries: usize) {
        if entries > 0 {
            let table = self.own();
            debug_assert!(table.listed.is_empty(), "only an empty table has no chain to build again");
            table.chain_for(entries);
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
        table.chain_for(entries.len());
        for (key, value) in entries {
            // Past the tag of a `string` come an array and an object.
            cyclic |= value[1] > COUNTED_TAG;
            if let Key::Word(word) = key {
                table.next = table.next.max(word.saturating_add(1));
            }
            table.add(Entries::hash(&key), key, value);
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

    /// Gives up a key and a value the table was to hold, and holds neither.
    fn discard(&self, key: Key, value: Slot) {
        let entries = self.entries();
        let mut gone = if entries.mixed { Self::of_mixed() } else { Self::new(entries.counted) };
        gone.put(key, value);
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
    table.find(&borrowed(kind, key)).map_or(std::ptr::null(), std::ptr::from_ref)
}

/// [`sharp_table_find`] of an `int`, in a table that has no other keys.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_table_find_int(table: ManuallyDrop<Keyed>, key: i64) -> *const Slot {
    let entries = table.entries();
    if entries.heads.is_empty() {
        let found = entries.listed.iter().find(|entry| entry.word == key.cast_unsigned() && !entry.is_gone());

        return found.map_or(std::ptr::null(), |entry| &raw const entry.value);
    }
    let mut place = entries.heads[entries.chain(key.cast_unsigned())];
    while let Some(entry) = entries.listed.get(place as usize) {
        if entry.word == key.cast_unsigned() {
            return &raw const entry.value;
        }
        place = entry.next;
    }

    std::ptr::null()
}

/// [`sharp_table_find`] of a `string`, in a table that has no other keys.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_table_find_text(table: ManuallyDrop<Keyed>, key: ManuallyDrop<Text>) -> *const Slot {
    let mark = key.key_hash() as u32 | TEXT_KEY;
    let entries = table.entries();
    let is = |entry: &Entry| {
        entry.mark == mark
            && (entry.word == key.0.0.as_ptr() as u64 || matches!(&*entry.key(), Key::Text(held) if held.same(&key)))
    };
    if entries.heads.is_empty() {
        let found = entries.listed.iter().find(|entry| is(entry) && !entry.is_gone());

        return found.map_or(std::ptr::null(), |entry| &raw const entry.value);
    }
    let mut place = entries.heads[entries.chain(u64::from(mark))];
    while let Some(entry) = entries.listed.get(place as usize) {
        if is(entry) {
            return &raw const entry.value;
        }
        place = entry.next;
    }

    std::ptr::null()
}

/// Adds or replaces a key of the table the slot holds, which takes the key and the two words of the value, none of a
/// `Set`'s.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_table_put(table: &mut Keyed, key: i64, kind: u8, first: u64, second: u64) -> bool {
    let value = [first, second];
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
#[cold]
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
    use std::collections::VecDeque;
    use std::rc::Rc;

    use super::END;
    use super::Elements;
    use super::Entries;
    use super::Held;
    use super::Key;
    use super::Keyed;
    use super::List;
    use super::Text;
    use crate::mixed::Mixed;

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

    #[test]
    fn a_run_of_a_list_of_any_values_lets_go_of_the_list() {
        let (first, last) = (Text::new(vec![b'a'; 20]), Text::new(vec![b'b'; 20]));
        let held = [&first, &last].map(|text| Held::from(Mixed::String(text.clone())));
        let list = List::new(held.to_vec());
        drop(held);
        let run = super::sharp_list_slice_mixed(list, 1, 1);
        assert_eq!((first.holders(), last.holders()), (1, 2));
        drop(run);

        assert_eq!(last.holders(), 1);
    }

    #[test]
    fn a_list_changes_at_both_ends_as_a_deque_does() {
        let held: Vec<Rc<usize>> = (0..7).map(Rc::new).collect();
        for grows in [2, 3, 4] {
            let (mut list, mut deque) = (Elements::new(Vec::new()), VecDeque::new());
            let mut seed = 7usize;
            for _ in 0..20_000 {
                seed = seed * 16_807 % 0x7FFF_FFFF;
                let (one, at) = (&held[seed % 7], seed / 64 % (deque.len() + 1));
                match seed / 8 % 8 {
                    turn if turn < grows && seed.is_multiple_of(2) => {
                        list.push(Rc::clone(one));
                        deque.push_back(one);
                    }
                    turn if turn < grows => {
                        list.insert(0, Rc::clone(one));
                        deque.push_front(one);
                    }
                    4 if at < deque.len() => {
                        assert_eq!(Some(&list.take(at)), deque.remove(at));
                    }
                    5 => {
                        list.insert(at, Rc::clone(one));
                        deque.insert(at, one);
                    }
                    6 if seed.is_multiple_of(3) => list.change(|elements| elements.shrink_to_fit()),
                    6 if seed.is_multiple_of(101) => {
                        let count = (deque.len() - at) / 2;
                        list.keep(at, count);
                        deque = deque.range(at..at + count).copied().collect();
                    }
                    _ if !deque.is_empty() => assert_eq!(Some(&list.take(0)), deque.pop_front()),
                    _ => {}
                }
                assert!(list.len() == deque.len() && list.capacity() >= list.len());
            }
            assert!(list.iter().eq(deque));
        }
        assert!(held.iter().all(|one| Rc::strong_count(one) == 1));
    }

    #[test]
    fn a_short_list_leaves_its_object_only_as_it_grows() {
        let held: Vec<Rc<usize>> = (0..7).map(Rc::new).collect();
        let mut seed = 11usize;
        for turn in 0..2_000 {
            let (mut list, mut deque) = (List::with_copies(&held[..turn % 5], turn % 5), VecDeque::new());
            deque.extend(&held[..turn % 5]);
            for _ in 0..turn % 40 {
                seed = seed * 16_807 % 0x7FFF_FFFF;
                let (one, at) = (&held[seed % 7], seed / 64 % (deque.len() + 1));
                match seed / 8 % 9 {
                    0..=2 => {
                        list.add(Rc::clone(one));
                        deque.push_back(one);
                    }
                    3 => {
                        list.insert(at, Rc::clone(one));
                        deque.insert(at, one);
                    }
                    4 if at < deque.len() => assert_eq!(Some(&list.take(at)), deque.remove(at)),
                    5 => {
                        list = list.ordered((0..deque.len()).rev().collect());
                        deque = deque.into_iter().rev().collect();
                    }
                    6 => {
                        let count = (deque.len() - at) / 2;
                        list = list.run(at, count);
                        deque = deque.range(at..at + count).copied().collect();
                    }
                    7 => {
                        let other = list.clone();
                        list.add(Rc::clone(one));
                        assert!(other.iter().eq(deque.iter().copied()));
                        deque.push_back(one);
                    }
                    8 => {
                        let more = (seed as i64).rem_euclid(9) + 1;
                        list = if seed.is_multiple_of(2) { list.expect(more) } else { list.with_room() };
                    }
                    _ if seed.is_multiple_of(5) => {
                        list.clear();
                        deque.clear();
                    }
                    _ => {}
                }
                assert!(list.iter().eq(deque.iter().copied()));
            }
        }
        assert!(held.iter().all(|one| Rc::strong_count(one) == 1));
    }
}
