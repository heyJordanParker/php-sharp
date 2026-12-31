//! A `List` of the fields of small objects, which it holds one after another in place of a reference to each. Compiled
//! code reads and writes it as any list. It says once how many words an element takes and which of them are counted
//! references, so one set of functions serves every class.

#![expect(clippy::multiple_unsafe_ops_per_block, reason = "the reads and writes of one list are safe for one reason")]

use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::ptr::NonNull;

use super::Around;
use super::Body;
use super::Header;
use super::List;
use super::Object;
use super::Reference;
use super::Table;
use super::places;
use super::starts_behind;
use super::wanted;
use super::wanted_ahead;
use crate::cycles::Each;
use crate::cycles::Visit;

/// The elements of a list, which start, count and have room for as [`super::Elements`] says of any other's.
#[repr(C)]
struct Fields {
    start: NonNull<u64>,
    length: usize,
    capacity: u32,
    around: Around,
    shape: Shape,
}

/// The most words of elements that a list keeps in its own object.
const BEHIND: usize = 16;

/// The most of them that a list which grows out of its object takes a larger object for.
const GROWN_BEHIND: usize = 40;

/// What each element is: its words, and a bit for each of them that is a counted reference or null.
#[derive(Clone, Copy)]
#[repr(C)]
struct Shape {
    words: u32,
    counted: u32,
}

/// A list whose elements lead to no object that can be in a cycle, and one whose elements may.
#[repr(transparent)]
struct Plain(Fields);

#[repr(transparent)]
struct Leading(Fields);

impl Body for Plain {
    #[inline(always)]
    fn behind(&self) -> usize {
        self.0.around.words()
    }

    #[inline(always)]
    fn is_all(&self) -> bool {
        self.0.shape.counted == 0 && self.0.around.words() > 0 && starts_behind(self, self.0.start)
    }
}

impl Body for Leading {
    const VISIT: Option<Visit> = Some(visit);

    fn behind(&self) -> usize {
        self.0.around.words()
    }
}

/// The table of a list of no elements that compiled code holds for good, where they could lead to a cycle.
#[unsafe(export_name = "sharp_leading_table")]
static LEADING: Table = Object::<Leading>::OF;

impl Shape {
    const fn size(self) -> usize {
        self.words as usize
    }

    /// Calls `each` with the place of each counted word of the elements: of one word of each element, and then of the
    /// next.
    #[inline(always)]
    fn each(self, words: usize, mut each: impl FnMut(usize)) {
        let mut left = self.counted;
        while left != 0 {
            let mut place = left.trailing_zeros() as usize;
            while place < words {
                each(place);
                place += self.size();
            }
            left &= left - 1;
        }
    }

    /// Takes one more holder of each object the words refer to.
    fn hold(self, words: &[u64]) {
        self.each(words.len(), |at| {
            if let Some(object) = object(words[at]) {
                // SAFETY: a counted word refers to a live object.
                std::mem::forget(unsafe { Reference::hold(object) });
            }
        });
    }

    /// Lets one holder of each go, of which `leads` says whether one can be in a cycle.
    #[inline]
    fn let_go(self, words: &[u64], leads: bool) {
        if self.counted == 0 {
        } else if leads {
            // SAFETY: the words are a holder of each object, which they give up here.
            self.let_go_each(words, |object| drop(unsafe { Reference::given(object) }));
        } else {
            // SAFETY: as above.
            self.let_go_each(words, |object| unsafe { Reference::let_go_plain(object) });
        }
    }

    /// Calls `go` on each object the words refer to.
    #[inline(never)]
    fn let_go_each(self, words: &[u64], go: impl Fn(NonNull<Header>)) {
        self.each(words.len(), |at| {
            if let Some(object) = object(words[at]) {
                go(object);
            }
        });
    }
}

fn object(word: u64) -> Option<NonNull<Header>> {
    NonNull::new(std::ptr::with_exposed_provenance_mut(word as usize))
}

impl Fields {
    fn new(words: Vec<u64>, shape: Shape) -> Self {
        let mut words = ManuallyDrop::new(words);
        // SAFETY: a `Vec`'s pointer is never null.
        let start = unsafe { NonNull::new_unchecked(words.as_mut_ptr()) };

        let capacity = places(words.capacity() / shape.size());

        Self { start, length: words.len() / shape.size(), capacity, around: Around::behind(0), shape }
    }

    /// Whether the elements stand in the room behind the object.
    fn is_behind(&self) -> bool {
        self.around.words() > 0 && std::ptr::eq(self.room().0.cast(), std::ptr::from_ref(self).wrapping_add(1))
    }

    /// Moves the elements to a room of their own, for as many as `capacity`.
    fn move_out(&mut self, capacity: usize) {
        let mut moved = Vec::with_capacity(capacity * self.shape.size());
        moved.extend_from_slice(self.words());
        self.become_of(moved);
    }

    /// Has the list hold the words in place of those it had, which are no longer its own.
    fn become_of(&mut self, words: Vec<u64>) {
        let mut held = Self::new(words, self.shape);
        held.around = Around::behind(self.around.words());
        *self = held;
    }

    /// Leaves so many more places before the elements, which start after them.
    fn skip(&mut self, count: usize) {
        let (size, skipped) = (self.shape.size(), self.around.skipped() + count);
        if skipped > Around::MOST {
            let (room, words) = self.room();
            // SAFETY: the elements move to the start of the list's own room.
            unsafe {
                std::ptr::copy(self.start.add(count * size).as_ptr(), room, self.length * size);
                self.start = NonNull::new_unchecked(room);
            }
            self.capacity = places(words / size);
            self.around = self.around.past(0);
            return;
        }
        // SAFETY: the list has as many places there.
        self.start = unsafe { self.start.add(count * size) };
        self.capacity -= places(count);
        self.around = self.around.past(skipped);
    }

    /// Where the room of the list starts, and how many words there is room for from there on.
    fn room(&self) -> (*mut u64, usize) {
        let (size, skipped) = (self.shape.size(), self.around.skipped());

        // SAFETY: the list has so many places before its start.
        (unsafe { self.start.sub(skipped * size) }.as_ptr(), (self.capacity as usize + skipped) * size)
    }

    /// Takes the element at an index the list has out of it, whose words another holds.
    fn take_out(&mut self, index: usize) {
        let size = self.shape.size();
        self.length -= 1;
        if index == 0 {
            return self.skip(1);
        }
        // SAFETY: the list has an element there, and those behind it take its place and the next ones.
        unsafe {
            let place = self.start.add(index * size);
            place.copy_from(place.add(size), (self.length - index) * size);
        }
    }

    fn words(&self) -> &[u64] {
        // SAFETY: `start` points at `length` elements of so many words.
        unsafe { std::slice::from_raw_parts(self.start.as_ptr(), self.length * self.shape.size()) }
    }

    /// Lets go of each element but the `length` from `start` on, which stay where they are.
    fn keep(&mut self, start: usize, length: usize, leads: bool) {
        let (size, end) = (self.shape.size(), start + length);
        self.shape.let_go(&self.words()[..start * size], leads);
        self.shape.let_go(&self.words()[end * size..], leads);
        self.length = length;
        self.skip(start);
    }

    /// Puts an element, which the words are, before the one at the index, or at the end.
    fn put_in(&mut self, index: usize, element: &[u64]) {
        let size = self.shape.size();
        if index > 0 {
            assert!(index <= self.length, "an element comes into a list or behind its last one");
            self.reserve(1, true);
            // SAFETY: there is room for one more, and the elements from there on move by one place.
            unsafe {
                let place = self.start.add(index * size);
                place.copy_to(place.add(size), (self.length - index) * size);
                place.copy_from_nonoverlapping(NonNull::from_ref(element).cast(), size);
            }
            self.length += 1;
            return;
        }
        if self.around.skipped() == 0 {
            let more = wanted_ahead(self.length, self.capacity as usize - self.length);
            self.reserve(more, true);
            let ahead = (self.capacity as usize - self.length).div_ceil(2).min(Around::MOST);
            // SAFETY: there is room for so many more elements.
            let start = unsafe { self.start.add(ahead * size) };
            // SAFETY: as above.
            unsafe { self.start.copy_to(start, self.length * size) };
            self.start = start;
            self.capacity -= places(ahead);
            self.around = self.around.past(ahead);
        }
        // SAFETY: the list has a place before its start.
        self.start = unsafe { self.start.sub(size) };
        // SAFETY: as above.
        unsafe { self.start.copy_from_nonoverlapping(NonNull::from_ref(element).cast(), size) };
        self.length += 1;
        self.capacity += 1;
        self.around = self.around.past(self.around.skipped() - 1);
    }

    /// Changes the words as a `Vec`'s. `change` leaves room for whole elements alone, so the room says what it is.
    fn change<R>(&mut self, change: impl FnOnce(&mut Vec<u64>) -> R) -> R {
        let size = self.shape.size();
        if self.is_behind() {
            self.move_out(self.length);
        }
        let (room, capacity) = self.room();
        if self.around.skipped() > 0 {
            // SAFETY: the elements move to the start of the list's own room.
            unsafe { std::ptr::copy(self.start.as_ptr(), room, self.length * size) };
        }
        // SAFETY: the parts are a `Vec`'s, which go back into `self` once it has changed.
        let mut words = unsafe { Vec::from_raw_parts(room, self.length * size, capacity) };
        let given = change(&mut words);
        self.become_of(words);

        given
    }

    /// Has the elements stand at the start of their room, where enough were taken out before them to make room for `more`.
    fn shift(&mut self, more: usize) -> bool {
        let (skipped, size) = (self.around.skipped(), self.shape.size());
        // As many places are won as elements move, or half as many.
        if skipped < more || skipped * 2 < self.length {
            return false;
        }
        let (room, words) = self.room();
        // SAFETY: the elements move to the start of the list's own room.
        unsafe {
            std::ptr::copy(self.start.as_ptr(), room, self.length * size);
            self.start = NonNull::new_unchecked(room);
        }
        self.capacity = places(words / size);
        self.around = self.around.past(0);

        true
    }

    /// Makes room for `more` elements: just so much, or where the list `doubles`, at least twice what it had.
    fn reserve(&mut self, more: usize, doubles: bool) {
        let capacity = self.capacity as usize;
        if capacity - self.length >= more {
            return;
        }
        if self.is_behind() && self.shift(more) {
            return;
        }
        let more = wanted(self.length, self.around.skipped(), more);
        let least = if doubles { (capacity * 2).max(4) } else { 0 };
        let total = (self.length + more).max(least);
        if self.is_behind() {
            return self.move_out(total);
        }
        let more = total - self.length;
        let size = self.shape.size();
        self.change(|words| words.reserve_exact(more * size));
    }
}

impl Drop for Plain {
    #[inline]
    fn drop(&mut self) {
        self.0.free(false);
    }
}

impl Drop for Leading {
    #[inline]
    fn drop(&mut self) {
        self.0.free(true);
    }
}

impl Fields {
    #[inline(always)]
    fn free(&self, leads: bool) {
        self.shape.let_go(self.words(), leads);
        if !self.is_behind() {
            self.free_room();
        }
    }

    #[inline(never)]
    fn free_room(&self) {
        let (room, capacity) = self.room();
        // SAFETY: the parts are those of a `Vec`, whose elements were let go.
        drop(unsafe { Vec::from_raw_parts(room, 0, capacity) });
    }
}

unsafe extern "C" fn visit(object: NonNull<Header>, each: Each, context: *mut c_void) {
    // SAFETY: only a list of fields that may lead to a cycle has this visit in its table.
    let fields = unsafe { &object.cast::<Object<Leading>>().as_ref().body.0 };
    let start = fields.start.as_ptr().cast::<*mut Header>();
    fields.shape.each(fields.length * fields.shape.size(), |at| {
        // SAFETY: the word is one of the list's own.
        let slot = unsafe { start.add(at) };
        // SAFETY: as above, and it is a counted reference or null.
        unsafe { each(slot, context) };
    });
}

/// A `List` of the fields of objects.
#[repr(transparent)]
pub struct FieldList(Reference);

impl Clone for FieldList {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl FieldList {
    fn new(fields: Fields, leads: bool) -> Self {
        Self(if leads { Reference::new(Leading(fields)) } else { Reference::new(Plain(fields)) })
    }

    /// The list of the elements the words are, whose references it holds once more.
    pub(super) fn holding(words: Vec<u64>, size: u32, counted: u32, leads: bool) -> Self {
        let shape = Shape { words: size, counted };
        shape.hold(&words);

        Self::new(Fields::new(words, shape), leads)
    }

    pub(super) fn into_reference(self) -> Reference {
        self.0
    }

    fn fields(&self) -> &Fields {
        // SAFETY: the object's body is `Fields`, whichever of the two tables it has.
        unsafe { &self.0.body::<Plain>().0 }
    }

    fn count(&self) -> usize {
        self.fields().length
    }

    /// A list of its kind that holds what the words refer to once more.
    fn with(&self, words: Vec<u64>) -> Self {
        let shape = self.fields().shape;
        shape.hold(&words);

        Self::new(Fields::new(words, shape), self.leads())
    }

    fn part(&self, start: usize, length: usize) -> Self {
        let size = self.size();

        self.with_copies(&self.fields().words()[start * size..(start + length) * size], length)
    }

    /// A list of its kind that holds what the words refer to once more, with room for as many elements as `room`: in its
    /// own object where that is enough.
    fn with_copies(&self, words: &[u64], room: usize) -> Self {
        let shape = self.fields().shape;
        shape.hold(words);

        Self::copied(words, room, shape, self.leads())
    }

    /// The list, which nobody else holds, with room for `more` elements, as [`Fields::reserve`] makes it: in a larger
    /// object where they are few.
    fn roomier(mut self, more: usize, doubles: bool) -> Self {
        let leads = self.leads();
        let fields = self.own();
        if fields.capacity as usize - fields.length >= more {
            return self;
        }
        let room = (fields.length + more).max(fields.length * 2);
        if room * fields.shape.size() > GROWN_BEHIND || !fields.is_behind() || fields.shift(more) {
            fields.reserve(more, doubles);
            return self;
        }
        let mut larger = Self::first(fields.shape, room, leads);
        let to = larger.own();
        // SAFETY: there is room for the elements, which are the old object's no more.
        unsafe { to.start.copy_from_nonoverlapping(fields.start, fields.length * fields.shape.size()) };
        to.length = std::mem::take(&mut fields.length);

        larger
    }

    /// The list with room for one more element, where nobody else holds it.
    #[inline(never)]
    fn longer(self) -> Self {
        if self.0.holders() > 1 {
            let count = self.count();
            return self.with_copies(self.fields().words(), count + count.max(self.few()));
        }

        self.roomier(1, true)
    }

    fn leads(&self) -> bool {
        self.0.header().table.get().visit.is_some()
    }

    /// A list of no elements with room for so many, one or more, in its own object.
    fn first(shape: Shape, room: usize, leads: bool) -> Self {
        let behind = room * shape.size();
        let fields = |start| Fields { start, length: 0, capacity: places(room), around: Around::behind(behind), shape };

        Self(if leads {
            Reference::with_room(behind, |start| Leading(fields(start)))
        } else {
            Reference::with_room(behind, |start| Plain(fields(start)))
        })
    }

    /// The list of the elements the words are, whose references it takes over, with room for as many as `room`.
    fn copied(words: &[u64], room: usize, shape: Shape, leads: bool) -> Self {
        let behind = room * shape.size();
        if behind == 0 || behind > BEHIND {
            let mut held = Vec::with_capacity(behind);
            held.extend_from_slice(words);

            return Self::new(Fields::new(held, shape), leads);
        }
        let list = Self::first(shape, room, leads);
        // SAFETY: nobody else holds the list yet, and it has room for the words.
        unsafe {
            let fields = &mut list.0.0.cast::<Object<Plain>>().as_mut().body.0;
            fields.start.copy_from_nonoverlapping(NonNull::from_ref(words).cast(), words.len());
            fields.length = words.len() / shape.size();
        }

        list
    }

    /// How many elements a list that starts to grow has room for.
    fn few(&self) -> usize {
        match self.size() {
            0..=4 => 4,
            5 => 3,
            6..=8 => 2,
            _ => 1,
        }
    }

    /// Where each element is.
    pub(crate) fn places(&self) -> Vec<*const u64> {
        self.fields().words().chunks_exact(self.size()).map(<[u64]>::as_ptr).collect()
    }

    /// The words of an element.
    pub(crate) fn size(&self) -> usize {
        self.fields().shape.size()
    }

    /// The elements by `order`, which says where each stood.
    pub(crate) fn ordered(mut self, order: Vec<usize>) -> Self {
        if self.0.holders() > 1 {
            return self.gathered(order.into_iter());
        }
        let fields = self.own();
        let (size, words) = (fields.shape.size(), fields.words());
        let ordered = match size {
            1 => gathered::<1>(words, &order),
            2 => gathered::<2>(words, &order),
            3 => gathered::<3>(words, &order),
            4 => gathered::<4>(words, &order),
            _ => order.iter().flat_map(|at| &words[at * size..][..size]).copied().collect(),
        };
        // SAFETY: as many words take the places of the ones they were read from.
        unsafe { fields.start.copy_from_nonoverlapping(NonNull::from_ref(&*ordered).cast(), ordered.len()) };

        self
    }

    /// The elements at the indexes, in their order.
    fn gathered(&self, indexes: impl ExactSizeIterator<Item = usize>) -> Self {
        let (all, size) = (self.fields().words(), self.size());
        let mut words = Vec::with_capacity(indexes.len() * size);
        for index in indexes {
            words.extend_from_slice(&all[index * size..(index + 1) * size]);
        }

        self.with(words)
    }

    /// Adds the elements that the words are, whose references it holds once more.
    fn extend(&mut self, words: &[u64]) {
        let fields = self.own();
        fields.shape.hold(words);
        fields.reserve(words.len() / fields.shape.size(), true);
        fields.change(|held| held.extend_from_slice(words));
    }

    /// What the object holds, once no other holder reads it: a list with other holders becomes a copy first.
    #[inline(always)]
    fn own(&mut self) -> &mut Fields {
        if self.0.holders() > 1 {
            self.leave();
        }

        // SAFETY: as in `fields`, and no other holder reads it.
        unsafe { &mut self.0.0.cast::<Object<Plain>>().as_mut().body.0 }
    }

    /// Leaves the list to its other holders, and becomes a copy of it.
    #[inline(never)]
    fn leave(&mut self) {
        *self = self.with_copies(self.fields().words(), self.count().max(self.few()));
    }
}

/// The elements of `SIZE` words in the order that says where each stood.
fn gathered<const SIZE: usize>(words: &[u64], order: &[usize]) -> Vec<u64> {
    let (elements, _) = words.as_chunks::<SIZE>();

    order.iter().map(|at| elements[*at]).collect::<Vec<_>>().into_flattened()
}

/// The `List` of the `count` elements at `values`, each `words` long, whose holder it becomes. A bit of `counted` says
/// which words are counted references, and `leads` whether one can be in a cycle.
///
/// # Safety
///
/// `values` points at `count` elements, which the caller gives up.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_list_fields(
    values: *const u64,
    count: usize,
    words: u32,
    counted: u32,
    leads: bool,
) -> FieldList {
    let shape = Shape { words, counted };
    // SAFETY: the caller's contract above.
    let values = unsafe { std::slice::from_raw_parts(values, count * shape.size()) };

    FieldList::copied(values, count, shape, leads)
}

/// The `List` of the elements of `left`, then of `right`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_join_fields(mut left: FieldList, right: FieldList) -> FieldList {
    if left.0.holders() > 1 {
        return left.with([left.fields().words(), right.fields().words()].concat());
    }
    left.extend(right.fields().words());

    left
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_own_fields(mut list: FieldList) -> FieldList {
    list.own();

    list
}

#[cold]
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_grow_fields(list: FieldList) -> FieldList {
    let few = list.few();
    if list.count() == 0 && few * list.size() <= BEHIND && list.0.holders() > 1 {
        return FieldList::first(list.fields().shape, few, list.leads());
    }

    list.longer()
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_expect_fields(list: Option<FieldList>, more: i64) -> Option<FieldList> {
    let list = list?;
    let size = list.size() * size_of::<u64>();
    let more = usize::try_from(more).unwrap_or(0);
    if more == 0 || more > List::<u64>::MOST / size || list.0.holders() > 1 {
        return Some(list);
    }
    let doubles = list.fields().capacity > 0;

    Some(list.roomier(more, doubles))
}

/// A list of no elements with room for as many as the caller is about to add, unless they take too much.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_roomy_fields(room: i64, words: u32, counted: u32, leads: bool) -> FieldList {
    let shape = Shape { words, counted };
    let most = List::<u64>::MOST / (shape.size() * size_of::<u64>());
    let room = usize::try_from(room).ok().filter(|room| (1..=most).contains(room));

    // As for any other list, the room is not the object's own.
    FieldList::new(Fields::new(Vec::with_capacity(room.unwrap_or(0) * shape.size()), shape), leads)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_reversed_fields(list: ManuallyDrop<FieldList>) -> FieldList {
    list.gathered((0..list.count()).rev())
}

/// The compiled code checks the range.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_slice_fields(mut list: FieldList, start: usize, length: usize) -> FieldList {
    if list.0.holders() > 1 || length < list.fields().capacity as usize / 2 {
        return list.part(start, length);
    }
    let leads = list.leads();
    list.own().keep(start, length, leads);

    list
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_clear_fields(list: &mut FieldList) {
    let leads = list.leads();
    let fields = list.own();
    let count = std::mem::take(&mut fields.length) * fields.shape.size();
    // SAFETY: the list had as many words there, which are nobody's now.
    fields.shape.let_go(unsafe { std::slice::from_raw_parts(fields.start.as_ptr(), count) }, leads);
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_extend_fields(list: &mut FieldList, more: ManuallyDrop<FieldList>) {
    list.extend(more.fields().words());
}

/// Takes the element at an index the list has out of it. The compiled code read it before, and becomes its holder.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_take_out_fields(list: ManuallyDrop<FieldList>, index: usize) {
    let mut list = list;
    list.own().take_out(index);
}

/// Puts the element at `value` at an index the list has, or just past its last. The list becomes its holder.
///
/// # Safety
///
/// `value` points at an element, which the caller gives up.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_list_put_in_fields(list: &mut FieldList, index: usize, value: *const u64) {
    let fields = list.own();
    // SAFETY: the caller's contract above.
    let value = unsafe { std::slice::from_raw_parts(value, fields.shape.size()) };
    fields.put_in(index, value);
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::mem::offset_of;

    use super::Fields;
    use super::Object;
    use super::Plain;
    use super::Shape;
    use crate::value::LIST;

    #[test]
    fn a_list_of_fields_is_read_as_any_list() {
        let body = offset_of!(Object<Plain>, body);
        let parts = [
            offset_of!(Fields, start),
            offset_of!(Fields, length),
            offset_of!(Fields, capacity),
            offset_of!(Fields, around),
        ];

        assert_eq!(parts.map(|part| body + part), LIST.offsets[2..]);
    }

    #[test]
    fn a_list_of_fields_changes_at_both_ends_as_a_deque_does() {
        let (mut list, mut deque) = (Fields::new(Vec::new(), Shape { words: 3, counted: 0 }), VecDeque::new());
        let mut seed = 7usize;
        for _ in 0..20_000 {
            seed = seed * 16_807 % 2_147_483_647;
            let (one, at) = ([seed as u64, 1, seed as u64 / 3], seed / 64 % (deque.len() + 1));
            match seed / 8 % 8 {
                0 => {
                    list.put_in(deque.len(), &one);
                    deque.push_back(one);
                }
                1..=2 => {
                    list.put_in(0, &one);
                    deque.push_front(one);
                }
                3 => {
                    list.put_in(at, &one);
                    deque.insert(at, one);
                }
                4 if at < deque.len() => {
                    list.take_out(at);
                    deque.remove(at);
                }
                5 if seed.is_multiple_of(101) => {
                    let count = (deque.len() - at) / 2;
                    list.keep(at, count, false);
                    deque = deque.range(at..at + count).copied().collect();
                }
                5 => list.reserve(seed % 9, true),
                _ if !deque.is_empty() => {
                    list.take_out(0);
                    deque.pop_front();
                }
                _ => {}
            }
            assert_eq!(list.length, deque.len());
        }
        assert!(list.words().iter().eq(deque.iter().flatten()));
    }
}
