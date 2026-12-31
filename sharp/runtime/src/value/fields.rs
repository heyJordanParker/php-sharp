//! A `List` of the fields of small objects, which it holds one after another in place of a reference to each. Compiled
//! code reads and writes it as any list. It says once how many words an element takes and which of them are counted
//! references, so one set of functions serves every class.

use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::ptr::NonNull;

use super::Body;
use super::Header;
use super::List;
use super::Object;
use super::Reference;
use super::places;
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
    skipped: u32,
    shape: Shape,
}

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

impl Body for Plain {}

impl Body for Leading {
    const VISIT: Option<Visit> = Some(visit);
}

impl Shape {
    const fn size(self) -> usize {
        self.words as usize
    }

    /// Calls `each` with the place of each counted word of the elements.
    fn each(self, words: usize, mut each: impl FnMut(usize)) {
        if self.counted == 0 {
            return;
        }
        for start in (0..words).step_by(self.size()) {
            let mut left = self.counted;
            while left != 0 {
                each(start + left.trailing_zeros() as usize);
                left &= left - 1;
            }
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

    /// Lets one holder of each go.
    fn let_go(self, words: &[u64]) {
        self.each(words.len(), |at| {
            if let Some(object) = object(words[at]) {
                // SAFETY: the words are a holder of the object, which they give up here.
                drop(unsafe { Reference::given(object) });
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

        Self { start, length: words.len() / shape.size(), capacity, skipped: 0, shape }
    }

    /// Where the room of the list starts, and how many words there is room for from there on.
    fn room(&self) -> (*mut u64, usize) {
        let (size, skipped) = (self.shape.size(), self.skipped as usize);

        // SAFETY: the list has so many places before its start.
        (unsafe { self.start.sub(skipped * size) }.as_ptr(), (self.capacity as usize + skipped) * size)
    }

    /// Takes the element at an index the list has out of it, whose words another holds.
    fn take_out(&mut self, index: usize) {
        let size = self.shape.size();
        if index > 0 {
            return self.change(|words| drop(words.drain(index * size..(index + 1) * size)));
        }
        // SAFETY: the next place is one of the list's, or its end.
        self.start = unsafe { self.start.add(size) };
        self.length -= 1;
        self.capacity -= 1;
        self.skipped += 1;
    }

    fn words(&self) -> &[u64] {
        // SAFETY: `start` points at `length` elements of so many words.
        unsafe { std::slice::from_raw_parts(self.start.as_ptr(), self.length * self.shape.size()) }
    }

    /// Lets go of each element but the `length` from `start` on, which stay where they are.
    fn keep(&mut self, start: usize, length: usize) {
        let (size, end) = (self.shape.size(), start + length);
        self.shape.let_go(&self.words()[..start * size]);
        self.shape.let_go(&self.words()[end * size..]);
        // SAFETY: the list has so many elements before the ones that stay.
        self.start = unsafe { self.start.add(start * size) };
        self.length = length;
        self.capacity -= places(start);
        self.skipped += places(start);
    }

    /// Puts an element, which the words are, before the one at the index, or at the end.
    fn put_in(&mut self, index: usize, element: &[u64]) {
        let size = self.shape.size();
        if index > 0 {
            self.reserve(1, true);
            let at = index * size;

            return self.change(|words| drop(words.splice(at..at, element.iter().copied())));
        }
        if self.skipped == 0 {
            let more = wanted_ahead(self.length, self.capacity as usize - self.length);
            self.reserve(more, true);
            let ahead = (self.capacity as usize - self.length).div_ceil(2);
            // SAFETY: there is room for so many more elements.
            let start = unsafe { self.start.add(ahead * size) };
            // SAFETY: as above.
            unsafe { self.start.copy_to(start, self.length * size) };
            self.start = start;
            self.capacity -= places(ahead);
            self.skipped = places(ahead);
        }
        // SAFETY: the list has a place before its start.
        self.start = unsafe { self.start.sub(size) };
        // SAFETY: as above.
        unsafe { self.start.copy_from_nonoverlapping(NonNull::from_ref(element).cast(), size) };
        self.length += 1;
        self.capacity += 1;
        self.skipped -= 1;
    }

    /// Changes the words as a `Vec`'s. `change` leaves room for whole elements alone, so the room says what it is.
    fn change<R>(&mut self, change: impl FnOnce(&mut Vec<u64>) -> R) -> R {
        let size = self.shape.size();
        let (room, capacity) = self.room();
        if self.skipped > 0 {
            // SAFETY: the elements move to the start of the list's own room.
            unsafe { std::ptr::copy(self.start.as_ptr(), room, self.length * size) };
        }
        // SAFETY: the parts are a `Vec`'s, which go back into `self` once it has changed.
        let mut words = unsafe { Vec::from_raw_parts(room, self.length * size, capacity) };
        let given = change(&mut words);
        std::mem::forget(std::mem::replace(self, Self::new(words, self.shape)));

        given
    }

    /// Makes room for `more` elements: just so much, or where the list `doubles`, at least twice what it had.
    fn reserve(&mut self, more: usize, doubles: bool) {
        let capacity = self.capacity as usize;
        if capacity - self.length >= more {
            return;
        }
        let more = wanted(self.length, self.skipped, more);
        let least = if doubles { (capacity * 2).max(4) } else { 0 };
        let more = (self.length + more).max(least) - self.length;
        let size = self.shape.size();
        self.change(|words| words.reserve_exact(more * size));
    }
}

impl Drop for Fields {
    fn drop(&mut self) {
        self.shape.let_go(self.words());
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

        Self::new(Fields::new(words, shape), self.0.header().table.get().visit.is_some())
    }

    fn part(&self, start: usize, length: usize) -> Self {
        let size = self.size();

        self.with(self.fields().words()[start * size..(start + length) * size].to_vec())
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
        let size = fields.shape.size();
        fields.change(|words| {
            *words = match size {
                1 => gathered::<1>(words, &order),
                2 => gathered::<2>(words, &order),
                3 => gathered::<3>(words, &order),
                4 => gathered::<4>(words, &order),
                _ => order.iter().flat_map(|at| &words[at * size..][..size]).copied().collect(),
            };
        });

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
    fn own(&mut self) -> &mut Fields {
        if self.0.holders() > 1 {
            *self = self.part(0, self.count());
        }

        // SAFETY: as in `fields`, and no other holder reads it.
        unsafe { &mut self.0.0.cast::<Object<Plain>>().as_mut().body.0 }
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

    FieldList::new(Fields::new(values.to_vec(), shape), leads)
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

#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_grow_fields(mut list: FieldList) -> FieldList {
    list.own().reserve(1, true);

    list
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_expect_fields(list: ManuallyDrop<Option<FieldList>>, more: i64) -> bool {
    let Some(mut list) = ManuallyDrop::into_inner(list).map(ManuallyDrop::new) else {
        return false;
    };
    let size = list.size() * size_of::<u64>();
    let more = usize::try_from(more).unwrap_or(0);
    if more == 0 || more > List::<u64>::MOST / size || list.0.holders() > 1 {
        return false;
    }
    let doubles = list.fields().capacity > 0;
    list.own().reserve(more, doubles);

    list.fields().capacity as usize - list.fields().length >= more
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
    list.own().keep(start, length);

    list
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_clear_fields(list: &mut FieldList) {
    let fields = list.own();
    let shape = fields.shape;
    let gone = fields.change(std::mem::take);
    shape.let_go(&gone);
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
            offset_of!(Fields, skipped),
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
                    list.keep(at, count);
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
