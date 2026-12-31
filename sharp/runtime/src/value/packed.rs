//! A `Map` or a `Set` whose entries take the bytes their types need: a key that is a small object lies in its entry as
//! its fields, and an entry of an `int` key has no room for more. Compiled code holds one where nothing but its own code
//! reads the table, and says the [`Shape`] of its entries each time, so the reads that are written into it know them.
//!
//! It keeps its entries in the order they were added, and chains them, as [`super::Keyed`] does. Each entry starts with
//! the place of the next one in its chain and the low half of its key's hash, and then come its key and its value. The
//! starts of the chains lie behind the last entry it has room for. A small table has all of that behind its own object, and
//! one with no entries is one that the program holds for good, as an empty list is.

#![expect(clippy::multiple_unsafe_ops_per_block, reason = "the reads and writes of one entry are safe for one reason")]

use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::ptr::NonNull;
use std::ptr::null_mut;

use super::Body;
use super::GONE;
use super::Header;
use super::List;
use super::Object;
use super::Reference;
use super::Table;
use super::Text;
use super::fields::FieldList;
use super::heads_of;
use crate::cycles::Each;
use crate::cycles::Visit;

/// What the entries of a table are.
#[derive(Clone, Copy)]
#[repr(C)]
pub struct Shape {
    /// The words of a key and of a value.
    key: u32,
    value: u32,
    /// A bit for each word of the key and then of the value that is a counted reference or null.
    counted: u32,
    kind: Kind,
    equals: Option<Equals>,
}

/// The `==` of a class on where two keys lie, which gives 0 where they differ.
type Equals = unsafe extern "C" fn(*const u64, *const u64) -> u8;

/// What tells two keys apart, which compiled code says.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
#[expect(dead_code, reason = "compiled code makes each of them")]
enum Kind {
    /// Their one word: a number, or the address of an object with no `==`.
    Int,
    /// The bytes of their `string`.
    Text,
    /// The `==` of their class, on their fields.
    Fields,
}

/// The place that ends a chain, and what an empty table reads as the start of each.
const END: u32 = u32::MAX;

/// What an empty table has for its chains.
#[unsafe(export_name = "sharp_no_heads")]
static NO_HEADS: [u32; 2] = [END; 2];

/// The room of a table that gets its first entry.
const FEW: usize = 4;

/// The most room that a table has behind its own object.
const BEHIND: usize = 4;

/// The word an entry starts with, before its key.
const HEAD: usize = 1;

#[repr(C)]
struct Entries {
    /// How many entries there are, which compiled code reads.
    length: usize,
    start: NonNull<u64>,
    /// How many places are filled, the removed ones included.
    places: usize,
    room: u32,
    /// A hash's product shifted by this is its chain.
    shift: u32,
    /// The place of the first entry of each chain, which lie behind the room for the entries.
    heads: *const u32,
    shape: &'static Shape,
}

/// A table whose entries lead to no object that can be in a cycle, and one whose entries may.
#[repr(transparent)]
struct Plain(Entries);

#[repr(transparent)]
struct Leading(Entries);

impl Body for Plain {
    fn behind(&self) -> usize {
        self.0.behind()
    }
}

impl Body for Leading {
    const VISIT: Option<Visit> = Some(visit);

    fn behind(&self) -> usize {
        self.0.behind()
    }
}

/// The table as compiled code holds it.
#[repr(transparent)]
pub struct Packed(Reference);

impl Shape {
    #[inline(always)]
    const fn size(&self) -> usize {
        HEAD + self.key as usize + self.value as usize
    }

    /// Calls `each` with each counted word of the entry at `entry`.
    #[inline]
    fn each(&self, entry: *mut u64, mut each: impl FnMut(*mut u64)) {
        let mut left = self.counted;
        while left != 0 {
            // SAFETY: the bits are of words the entry has.
            each(unsafe { entry.add(HEAD + left.trailing_zeros() as usize) });
            left &= left - 1;
        }
    }
}

/// The hash of a `string` that is a key.
fn hash_of(text: &Text) -> u64 {
    text.key_hash() & u64::from(u32::MAX)
}

fn is_one(one: &Text, other: &Text) -> bool {
    one.0.0 == other.0.0 || one.same(other)
}

fn object(word: u64) -> Option<NonNull<Header>> {
    NonNull::new(std::ptr::with_exposed_provenance_mut(word as usize))
}

/// Takes one more holder of the object a counted word refers to.
fn hold(word: *mut u64) {
    // SAFETY: the word is one of an entry, and refers to a live object or is null.
    if let Some(object) = object(unsafe { word.read() }) {
        // SAFETY: as above.
        std::mem::forget(unsafe { Reference::hold(object) });
    }
}

/// Lets the holder that a counted word is go.
fn let_go(word: *mut u64) {
    // SAFETY: the word is one of an entry, which gives its holder up here.
    if let Some(object) = object(unsafe { word.read() }) {
        // SAFETY: as above.
        drop(unsafe { Reference::given(object) });
    }
}

/// The next entry of the chain, and the half of its hash the entry holds.
#[inline(always)]
const fn head(next: u32, hash: u64) -> u64 {
    next as u64 | (hash << 32)
}

/// Whether the entry holds the half of the hash.
#[inline(always)]
fn holds_hash(entry: *const u64, hash: u64) -> bool {
    // SAFETY: each entry starts with its head.
    (unsafe { entry.read() } >> 32) as u32 == hash as u32
}

#[inline(always)]
fn holds_int(entry: *const u64, key: u64) -> bool {
    // SAFETY: each entry holds its key after its head.
    unsafe { entry.add(HEAD).read() == key }
}

#[inline(always)]
fn holds_text(entry: *const u64, hash: u64, key: &Text) -> bool {
    // SAFETY: as above, and the key of this one is a `string`.
    holds_hash(entry, hash) && is_one(unsafe { &*entry.add(HEAD).cast::<ManuallyDrop<Text>>() }, key)
}

#[inline(always)]
fn chain(hash: u64, shift: u32) -> usize {
    // As `super::chain_of`.
    hash.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_shr(shift) as usize
}

/// The words that hold as many entries and the heads of their chains.
const fn words_for(room: usize, size: usize) -> usize {
    room * size + heads_of(room).div_ceil(2)
}

impl Entries {
    fn new(shape: &'static Shape) -> Self {
        Self { length: 0, start: NonNull::dangling(), places: 0, room: 0, heads: NO_HEADS.as_ptr(), shift: 63, shape }
    }

    /// The entry at a place, which the table has.
    #[inline(always)]
    fn at(&self, place: usize, size: usize) -> *mut u64 {
        // SAFETY: the table has as many entries as it has places.
        unsafe { self.start.as_ptr().add(place * size) }
    }

    /// The entry of `size` words that `is` says is the one of the key with the hash, or null.
    #[inline(always)]
    fn find(&self, hash: u64, size: usize, is: impl Fn(*const u64) -> bool) -> *mut u64 {
        // SAFETY: the shift leaves a chain the table has.
        let first = unsafe { self.heads.add(chain(hash, self.shift)).read() };

        self.find_from(first, size, is)
    }

    /// [`Self::find`] from the place on of a chain.
    #[inline(always)]
    fn find_from(&self, first: u32, size: usize, is: impl Fn(*const u64) -> bool) -> *mut u64 {
        let mut place = first;
        while place != END {
            let entry = self.at(place as usize, size);
            if is(entry) {
                return entry;
            }
            // SAFETY: a chain leads to entries of the table alone.
            place = unsafe { entry.read() } as u32;
        }

        null_mut()
    }

    /// The entry of the key at `key`, or null.
    ///
    /// # Safety
    ///
    /// `key` points at a key of the table, whose hash is `hash`.
    unsafe fn find_any(&self, key: *const u64, hash: u64) -> *mut u64 {
        let size = self.shape.size();
        match self.shape.kind {
            Kind::Int => self.find(hash, size, |entry| holds_int(entry, hash)),
            Kind::Text => {
                // SAFETY: the caller's contract above.
                let key = unsafe { &*key.cast::<ManuallyDrop<Text>>() };

                self.find(hash, size, |entry| holds_text(entry, hash, key))
            }
            Kind::Fields => self.find(hash, size, |entry| {
                // SAFETY: as above, and the function is of keys of the shape.
                holds_hash(entry, hash)
                    && self.shape.equals.is_some_and(|same| unsafe { same(entry.add(HEAD), key) } != 0)
            }),
        }
    }

    fn is_gone(entry: *const u64) -> bool {
        // SAFETY: each entry starts with its head.
        unsafe { entry.read() as u32 == GONE }
    }

    /// The entries that were not removed.
    fn each(&self) -> impl DoubleEndedIterator<Item = *mut u64> {
        let size = self.shape.size();

        (0..self.places).map(move |place| self.at(place, size)).filter(|entry| !Self::is_gone(*entry))
    }

    fn heads(&mut self) -> &mut [u32] {
        if self.room == 0 {
            return &mut [];
        }
        // SAFETY: a table with room has as many heads for it, which it alone holds.
        unsafe { std::slice::from_raw_parts_mut(self.heads.cast_mut(), heads_of(self.room as usize)) }
    }

    /// The words that lie behind the object.
    fn behind(&self) -> usize {
        if self.is_behind() { words_for(self.room as usize, self.shape.size()) } else { 0 }
    }

    fn is_behind(&self) -> bool {
        self.room > 0 && std::ptr::eq(self.start.as_ptr(), std::ptr::from_ref(self).wrapping_add(1).cast())
    }

    /// The words of all the room and of the heads, as the `Vec` they came from, where they don't lie behind the object.
    fn words(&mut self) -> Vec<u64> {
        let size = self.shape.size();
        let all = if self.room == 0 { 0 } else { words_for(self.room as usize, size) };

        // SAFETY: the parts are a `Vec`'s, which whoever takes it gives back or drops.
        unsafe { Vec::from_raw_parts(self.start.as_ptr(), self.places * size, all) }
    }

    /// Holds the words, which have the room for so many entries and their heads, and chains the entries.
    fn hold(&mut self, words: Vec<u64>, room: usize) {
        let mut words = ManuallyDrop::new(words);
        // SAFETY: a `Vec`'s pointer is never null.
        self.hold_at(unsafe { NonNull::new_unchecked(words.as_mut_ptr()) }, room);
    }

    #[inline(always)]
    fn hold_at(&mut self, start: NonNull<u64>, room: usize) {
        self.start = start;
        // SAFETY: the heads lie behind the room for the entries.
        self.heads = unsafe { start.as_ptr().add(room * self.shape.size()).cast() };
        self.room = room as u32;
        self.shift = 64 - heads_of(room).ilog2();
        self.chain_all();
    }

    /// Takes the gaps out when they are more than one entry in 32, and else doubles the room, where it doesn't lie behind
    /// the object. It says whether there is room now.
    #[cold]
    #[inline(never)]
    fn make_room(&mut self) -> bool {
        let size = self.shape.size();
        if self.places > self.length + (self.length >> 5) {
            let mut kept = 0;
            for place in 0..self.places {
                let entry = self.at(place, size);
                if !Self::is_gone(entry) {
                    // SAFETY: both are places of the table, and the first is no later than the second.
                    unsafe { std::ptr::copy(entry, self.at(kept, size), size) };
                    kept += 1;
                }
            }
            self.places = kept;
            self.chain_all();
        } else if self.is_behind() {
            return false;
        } else {
            let room = (self.room as usize * 2).max(FEW);
            let mut words = self.words();
            words.reserve_exact(words_for(room, size) - words.len());
            self.hold(words, room);
        }

        true
    }

    #[inline(always)]
    fn chain_all(&mut self) {
        self.heads().fill(END);
        if self.places > 0 {
            self.chain_each();
        }
    }

    #[inline(never)]
    fn chain_each(&mut self) {
        let (size, shift, places, start) = (self.shape.size(), self.shift, self.places, self.start.as_ptr());
        let is_int = self.shape.kind == Kind::Int;
        let heads = self.heads();
        for place in 0..places {
            // SAFETY: the table has as many entries, each of a head and a key at least.
            unsafe {
                let entry = start.add(place * size);
                let held = entry.read();
                if held as u32 == GONE {
                    continue;
                }
                let hash = if is_int { entry.add(HEAD).read() } else { held >> 32 };
                let first = &mut heads[chain(hash, shift)];
                entry.write(head(*first, held >> 32));
                *first = place as u32;
            }
        }
    }

    /// Lets go of what the entries hold.
    fn let_go(&self) {
        if self.shape.counted != 0 {
            self.each().for_each(|entry| self.shape.each(entry, let_go));
        }
    }

    /// A table with room for so many entries that holds those of this one, whose holders of what they refer to it takes
    /// over.
    fn moved(&self, room: usize, leads: bool) -> Packed {
        let size = self.shape.size();
        let mut entries = Self::new(self.shape);
        let fill = |start: *mut u64| {
            for (place, entry) in self.each().enumerate() {
                // SAFETY: the room is for as many entries as this table has at least, and is apart from them.
                unsafe { start.add(place * size).copy_from_nonoverlapping(entry, size) };
            }
        };
        if room > BEHIND {
            let mut words = Vec::with_capacity(words_for(room, size));
            fill(words.as_mut_ptr());
            (entries.length, entries.places) = (self.length, self.length);
            entries.hold(words, room);
            return Packed::new(entries, leads);
        }
        let place = |start: NonNull<u64>| {
            fill(start.as_ptr());
            (entries.length, entries.places) = (self.length, self.length);
            entries.hold_at(start, room);

            entries
        };
        let words = words_for(room, size);

        Packed(if leads {
            Reference::with_room(words, |start| Leading(place(start)))
        } else {
            Reference::with_room(words, |start| Plain(place(start)))
        })
    }
}

impl Drop for Entries {
    fn drop(&mut self) {
        self.let_go();
        if !self.is_behind() {
            drop(self.words());
        }
    }
}

unsafe extern "C" fn visit(object: NonNull<Header>, each: Each, context: *mut c_void) {
    // SAFETY: only a table whose entries may lead to a cycle has this visit in its table.
    let entries = unsafe { &object.cast::<Object<Leading>>().as_ref().body.0 };
    for entry in entries.each() {
        // SAFETY: the word is one of the table's own, and a counted reference or null.
        entries.shape.each(entry, |word| unsafe { each(word.cast::<*mut Header>(), context) });
    }
}

impl Packed {
    fn new(entries: Entries, leads: bool) -> Self {
        Self(if leads { Reference::new(Leading(entries)) } else { Reference::new(Plain(entries)) })
    }

    /// A table of no entries that has the room for its first ones behind it.
    fn first(shape: &'static Shape, leads: bool) -> Self {
        let entries = |start| {
            let mut entries = Entries::new(shape);
            entries.hold_at(start, FEW);

            entries
        };
        let words = words_for(FEW, shape.size());

        Self(if leads {
            Reference::with_room(words, |start| Leading(entries(start)))
        } else {
            Reference::with_room(words, |start| Plain(entries(start)))
        })
    }

    #[inline(always)]
    fn entries(&self) -> &Entries {
        // SAFETY: the object's body is `Entries`, whichever of the two tables it has.
        unsafe { &self.0.body::<Plain>().0 }
    }

    /// What the object holds, once no other holder reads it: a table with other holders becomes a copy first.
    fn own(&mut self) -> &mut Entries {
        if self.0.holders() > 1 {
            let entries = self.entries();
            if entries.places == 0 {
                *self = Self::first(entries.shape, self.leads());
                return self.alone();
            }
            entries.each().for_each(|entry| entries.shape.each(entry, hold));
            *self = entries.moved(entries.length.next_power_of_two().max(FEW), self.leads());
        }

        self.alone()
    }

    /// What the object holds, which has one holder.
    fn alone(&mut self) -> &mut Entries {
        // SAFETY: as in `entries`, and no other holder reads it.
        unsafe { &mut self.0.0.cast::<Object<Plain>>().as_mut().body.0 }
    }

    fn leads(&self) -> bool {
        self.0.header().table.get().visit.is_some()
    }

    /// The table with room for one more entry, which has one holder: a new object where all that it has room for lies
    /// behind this one.
    #[cold]
    #[inline(never)]
    fn with_room(mut self) -> Self {
        if self.alone().make_room() {
            return self;
        }
        let leads = self.leads();
        let entries = self.alone();
        let larger = entries.moved(entries.room as usize * 2, leads);
        // The new one holds what the entries refer to.
        (entries.length, entries.places) = (0, 0);

        larger
    }
}

/// The table of an empty `Map` whose entries can lead to an object that is in a cycle.
#[unsafe(export_name = "sharp_leading_entries")]
static LEADING: Table = Object::<Leading>::OF;

/// The hash of a `string` that is a key, for the functions that take one. That of an `int` is the number.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_packed_hash_text(key: ManuallyDrop<Text>) -> u64 {
    hash_of(&key)
}

/// The entry of an `int`, or null. Each entry has `size` words.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_packed_find_int(table: ManuallyDrop<Packed>, key: u64, size: usize) -> *mut u64 {
    table.entries().find(key, size, |entry| holds_int(entry, key))
}

/// The entry of a `string`, or null.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_packed_find_text(
    table: ManuallyDrop<Packed>,
    key: ManuallyDrop<Text>,
    hash: u64,
    size: usize,
) -> *mut u64 {
    let entries = table.entries();
    // SAFETY: the shift leaves a chain the table has, which starts with an entry of the table.
    unsafe {
        let place = entries.heads.add(chain(hash, entries.shift)).read();
        if place == END {
            return null_mut();
        }
        let first = entries.at(place as usize, size);
        // Most lookups of a text that the program holds find the text itself.
        if first.add(HEAD).cast::<NonNull<Header>>().read() == key.0.0 {
            return first;
        }
    }

    find_text(table, key, hash, size)
}

/// It calls nothing before it returns, so it keeps no register: a key that takes more to compare is looked for by
/// [`find_long`] from there on.
#[inline(never)]
extern "C" fn find_text(table: ManuallyDrop<Packed>, key: ManuallyDrop<Text>, hash: u64, size: usize) -> *mut u64 {
    let entries = table.entries();
    // SAFETY: the shift leaves a chain the table has, which leads to entries of the table alone, and each holds its key
    // after its head.
    unsafe {
        let mut place = entries.heads.add(chain(hash, entries.shift)).read();
        while place != END {
            let entry = entries.at(place as usize, size);
            if holds_hash(entry, hash) {
                let held = &*entry.add(HEAD).cast::<ManuallyDrop<Text>>();
                match held.same_at_once(&key) {
                    Some(true) => return entry,
                    Some(false) => {}
                    None => return find_long(table, key, hash, size, place),
                }
            }
            place = entry.read() as u32;
        }
    }

    null_mut()
}

#[inline(never)]
extern "C" fn find_long(
    table: ManuallyDrop<Packed>,
    key: ManuallyDrop<Text>,
    hash: u64,
    size: usize,
    place: u32,
) -> *mut u64 {
    table.entries().find_from(place, size, |entry| holds_text(entry, hash, &key))
}

/// The entry of the fields at `key`, or null. A program writes the function it gives into its own copy of this one.
///
/// # Safety
///
/// `key` points at a key of the table, whose hash is `hash`, and `equals` compares two such keys.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_packed_find_fields(
    table: ManuallyDrop<Packed>,
    key: *const u64,
    hash: u64,
    size: usize,
    equals: Equals,
) -> *mut u64 {
    table.entries().find(hash, size, |entry| {
        // SAFETY: the caller's contract above, and each entry holds its key after its head.
        holds_hash(entry, hash) && unsafe { equals(entry.add(HEAD), key) } != 0
    })
}

/// The table with one holder: a copy of one with other holders.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_packed_own(mut table: Packed) -> Packed {
    table.own();

    table
}

/// Adds an entry for a key the table does not have, whose key and value the caller writes after its head: it is the last
/// one. Nobody else holds the table, which may be another object then.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_packed_add(mut table: Packed, hash: u64) -> Packed {
    if table.entries().places == table.entries().room as usize {
        table = table.with_room();
    }
    let entries = table.alone();
    let place = entries.places;
    let entry = entries.at(place, entries.shape.size());
    // SAFETY: the shift leaves a chain the table has, and there is room at the place.
    unsafe {
        let first = entries.heads.cast_mut().add(chain(hash, entries.shift));
        entry.write(head(first.read(), hash));
        first.write(place as u32);
    }
    entries.places += 1;
    entries.length += 1;

    table
}

/// Removes the key, and says whether the table had it.
///
/// # Safety
///
/// `key` points at a key of the table's shape, whose hash is `hash`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_packed_remove(table: &mut Packed, key: *const u64, hash: u64) -> bool {
    let shape = table.entries().shape;
    // SAFETY: the caller's contract above.
    if unsafe { table.entries().find_any(key, hash) }.is_null() {
        return false;
    }
    let size = shape.size();
    // A copy holds the entry elsewhere.
    let entries = table.own();
    // SAFETY: as above.
    let found = unsafe { entries.find_any(key, hash) };
    // SAFETY: the entry is one of the table's.
    let place = unsafe { found.offset_from_unsigned(entries.start.as_ptr()) } / size;
    // SAFETY: as above.
    let after = unsafe { found.read() } as u32;
    let first = chain(hash, entries.shift);
    if entries.heads()[first] == place as u32 {
        entries.heads()[first] = after;
    } else {
        let mut before = entries.heads()[first];
        loop {
            let entry = entries.at(before as usize, size);
            // SAFETY: a chain leads to entries of the table alone, one of which leads to the one that goes.
            let held = unsafe { entry.read() };
            if held as u32 == place as u32 {
                // SAFETY: as above.
                unsafe { entry.write(head(after, held >> 32)) };
                break;
            }
            before = held as u32;
        }
    }
    // SAFETY: the entry has as many words.
    let mut gone = unsafe { std::slice::from_raw_parts(found, size) }.to_vec();
    // SAFETY: as above.
    unsafe {
        std::ptr::write_bytes(found, 0, size);
        found.write(head(GONE, 0));
    }
    entries.length -= 1;
    while entries.places > 0 && Entries::is_gone(entries.at(entries.places - 1, size)) {
        entries.places -= 1;
    }
    shape.each(gone.as_mut_ptr(), let_go);

    true
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_packed_clear(table: &mut Packed) {
    *table = Packed::new(Entries::new(table.entries().shape), table.leads());
}

/// The `List` of the keys, in the order they were added, of which `leads` says whether one can lead to an object that is
/// in a cycle.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_packed_keys(table: ManuallyDrop<Packed>, leads: bool) -> Reference {
    let entries = table.entries();
    let size = entries.shape.key as usize;
    let mut words = Vec::with_capacity(entries.length * size);
    for entry in entries.each() {
        // SAFETY: each entry holds its key after its head.
        words.extend_from_slice(unsafe { std::slice::from_raw_parts(entry.add(HEAD), size) });
    }
    let counted = entries.shape.counted & ((1 << size) - 1);
    match entries.shape.kind {
        Kind::Int if counted != 0 => listed(words),
        Kind::Int => List::new(words.into_iter().map(u64::cast_signed).collect::<Vec<i64>>()).0,
        Kind::Text => listed(words),
        Kind::Fields => FieldList::holding(words, entries.shape.key, counted, leads).into_reference(),
    }
}

/// The `List` of the values, in the order their keys were added, each of `size` bytes: 1 for a `bool`, else 8.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_packed_values(table: ManuallyDrop<Packed>, size: usize) -> Reference {
    let entries = table.entries();
    let key = entries.shape.key as usize;
    // SAFETY: each entry of a `Map` holds its value after its key.
    let values = entries.each().map(|entry| unsafe { entry.add(HEAD + key).read() });
    if entries.shape.counted >> key != 0 {
        return listed(values.collect());
    }
    if size == 1 {
        return List::new(values.map(|value| value & 0xff != 0).collect::<Vec<_>>()).0;
    }

    List::new(values.map(u64::cast_signed).collect::<Vec<_>>()).0
}

/// The `List` of the values, each the fields of an object, of which `leads` says whether one can lead to an object that
/// is in a cycle.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_packed_values_of_fields(table: ManuallyDrop<Packed>, leads: bool) -> Reference {
    let entries = table.entries();
    let (key, size) = (entries.shape.key as usize, entries.shape.value as usize);
    let mut words = Vec::with_capacity(entries.length * size);
    for entry in entries.each() {
        // SAFETY: each entry of a `Map` holds its value after its key.
        words.extend_from_slice(unsafe { std::slice::from_raw_parts(entry.add(HEAD + key), size) });
    }

    FieldList::holding(words, entries.shape.value, entries.shape.counted >> key, leads).into_reference()
}

/// The `List` of the objects the words refer to, each held once more.
fn listed(words: Vec<u64>) -> Reference {
    let held = words.into_iter().filter_map(object).map(|object| {
        // SAFETY: a counted word refers to a live object.
        unsafe { Reference::hold(object) }
    });

    List::new(held.collect::<Vec<_>>()).0
}

#[cfg(test)]
mod tests {
    use std::mem::offset_of;

    use super::Entries;
    use super::Object;
    use super::Plain;
    use crate::value::KEYED;

    #[test]
    fn a_packed_table_is_counted_as_any_table() {
        let body = offset_of!(Object<Plain>, body);
        let parts = [offset_of!(Entries, length), offset_of!(Entries, start), offset_of!(Entries, places)];

        assert_eq!(parts.map(|part| body + part), KEYED.offsets[2..]);
    }
}
