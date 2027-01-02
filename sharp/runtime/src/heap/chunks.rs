//! The memory that pieces are cut from, in chunks of one size each.
//!
//! A program that is done with many pieces of one size may need another size next. So before the lists take a new
//! chunk, those of whose pieces none is in use are found, once enough memory is free to be worth it. The kernel takes
//! their memory back before large memory is mapped. Neither taking a piece nor giving it back does anything for it.

use std::ptr::NonNull;
use std::ptr::null_mut;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

use super::BINS;
use super::END;
use super::Free;
use super::HANDED;
use super::HELD;
use super::KEPT;
use super::MOST;
use super::SIZES;
use super::area_of;
use super::count;
use super::give_spares_beyond;
use super::hand_on;
use super::lock::Lock;
use super::pages::PAGE;
use super::pages::give_to_kernel;
use super::pages::keep_within;
use super::signed;
use super::size_of_bin;
use super::written;

/// The bytes of a chunk, which starts at a multiple of them.
pub(super) const CHUNK: usize = 64 * 1024;

/// What stands before the pieces, as large as a line of the cache, so a piece of that size is in one.
const HEAD: usize = 64;

/// The least memory that is free before chunks are looked for.
const WORTH: usize = 512 * 1024;

/// What a chunk whose memory the kernel took back has in place of its pieces.
const GIVEN: usize = usize::MAX;

/// The start of a chunk.
#[repr(C)]
struct Head {
    /// How many pieces it holds, or 0 for one that holds runs of several sizes.
    pieces: usize,
    /// How many of them a look found free. It is 0 while none runs.
    free: usize,
    /// The next chunk that is in no use.
    next: *mut Head,
}

/// The chunks that are in no use.
pub(super) static EMPTY: Lock<Empty> = Lock::new(Empty(null_mut()));

pub(super) struct Empty(*mut Head);

// SAFETY: a chunk in no use is no thread's until one takes it.
unsafe impl Send for Empty {}

/// The part of the program's last area that is in no chunk yet, and the part of the last mixed chunk in no run.
pub(super) static AREA: Lock<Area> = Lock::new(Area { start: 0, left: 0, size: 512 * 1024, run: 0, run_left: 0 });

pub(super) struct Area {
    start: usize,
    left: usize,
    /// The bytes of the area before it.
    size: usize,
    run: usize,
    run_left: usize,
}

/// The free bytes in the lists that threads handed on, and how many there were after the last look.
pub(super) static LISTED: AtomicUsize = AtomicUsize::new(0);

static LOOKED: AtomicUsize = AtomicUsize::new(0);

impl Area {
    fn chunk(&mut self, pieces: usize) -> *mut Head {
        if self.left < CHUNK {
            // Untouched memory costs nothing, so each area is twice the one before it, and few are mapped.
            self.size = (self.size * 2).min(256 * 1024 * 1024);
            let mapped = area_of(self.size).map_or_else(|| crate::throw::sharp_out_of_memory(), NonNull::as_ptr);
            let start = (mapped as usize).next_multiple_of(CHUNK);
            self.left = self.size - (start - mapped as usize);
            self.start = start;
        }
        let chunk = self.start as *mut Head;
        self.start += CHUNK;
        self.left -= CHUNK;
        // SAFETY: the chunk is in no use, and starts at a multiple of its size.
        unsafe { chunk.write(Head { pieces, free: 0, next: null_mut() }) };

        chunk
    }
}

/// `size` bytes for pieces of several sizes, at most half a chunk, which start at a multiple of 16.
pub(super) fn run_of(size: usize) -> *mut u8 {
    count(signed(size));
    let mut area = AREA.lock();
    if area.run_left < size {
        area.run = area.chunk(0) as usize + HEAD;
        area.run_left = CHUNK - HEAD;
    }
    let run = area.run;
    area.run += size;
    area.run_left -= size;

    run as *mut u8
}

/// A chunk for pieces of the size, and the bytes they take in it.
pub(super) fn chunk_of(size: usize) -> (*mut u8, usize) {
    let pieces = (CHUNK - HEAD) / size;
    let chunk = empty().map_or_else(
        || {
            keep_within(CHUNK);
            give_spares_beyond(CHUNK);
            count(signed(CHUNK));

            AREA.lock().chunk(pieces)
        },
        |chunk| {
            // SAFETY: the chunk is this thread's now.
            unsafe {
                if (*chunk).pieces == GIVEN {
                    count(signed(CHUNK - PAGE));
                }
                chunk.write(Head { pieces, free: 0, next: null_mut() });
            }

            chunk
        },
    );

    (chunk.wrapping_byte_add(HEAD).cast(), pieces * size)
}

/// A chunk that is in no use, which it looks for where enough memory is free.
fn empty() -> Option<*mut Head> {
    let taken = || {
        let mut empty = EMPTY.lock();
        let chunk = empty.0;
        if chunk.is_null() {
            return None;
        }
        // SAFETY: the chunk is in no use, and the list is this thread's while it holds the lock.
        empty.0 = unsafe { (*chunk).next };

        Some(chunk)
    };
    if let Some(chunk) = taken() {
        return Some(chunk);
    }
    look_where_worth();

    taken()
}

/// Looks for chunks that are in no use where enough memory is free.
fn look_where_worth() {
    let own: usize = BINS.with(|bins| {
        // SAFETY: a list's piece is free.
        bins.iter().enumerate().map(|(index, bin)| unsafe { (*bin.free.get()).count } * size_of_bin(index)).sum()
    });
    let free = LISTED.load(Ordering::Relaxed) + own;
    let held = usize::try_from(HELD.load(Ordering::Relaxed)).unwrap_or_default();
    if free.saturating_sub(LOOKED.load(Ordering::Relaxed)) < WORTH.max(held / 8) {
        return;
    }
    look();
    LOOKED.store(LISTED.load(Ordering::Relaxed), Ordering::Relaxed);
}

/// Has the kernel take the memory of the chunks in no use back, where the program never held as much as it will with
/// `more` bytes.
pub(super) fn give_empty(more: usize) {
    keep_within(more);
    if written().saturating_add(signed(more)) <= MOST.load(Ordering::Relaxed) {
        return;
    }
    look_where_worth();
    let empty = EMPTY.lock();
    let mut chunk = empty.0;
    // SAFETY: the chunks are in no use, and the list is this thread's while it holds the lock.
    unsafe {
        // The last ones come first, so the kernel has the memory of all that follow one it has.
        while !chunk.is_null() && (*chunk).pieces != GIVEN {
            // The first page says which chunk is next, so it stays.
            give_to_kernel(chunk as usize + PAGE, CHUNK - PAGE);
            count(-signed(CHUNK - PAGE));
            (*chunk).pieces = GIVEN;
            chunk = (*chunk).next;
        }
    }
}

/// Finds the chunks none of whose pieces is in use. A piece in the list of another thread counts as used.
#[cold]
fn look() {
    BINS.with(|bins| {
        for (index, bin) in bins.iter().enumerate() {
            hand_on(bin, index);
        }
    });
    for index in 0..SIZES {
        look_at(index);
    }
}

/// The chunk the piece is in.
fn head_of(piece: *const Free) -> *mut Head {
    piece.map_addr(|address| address & !(CHUNK - 1)).cast_mut().cast()
}

fn look_at(index: usize) {
    let mut handed = HANDED[index].lock();
    // SAFETY: every piece of the lists is free, and theirs alone while this holds the lock. So is what the head of their
    // chunk counts, since each chunk has pieces of one size.
    unsafe {
        let mut any = false;
        each(handed.0, &mut |piece| {
            let head = head_of(piece);
            (*head).free += 1;
            any |= (*head).free == (*head).pieces;
        });
        if !any {
            each(handed.0, &mut |piece| (*head_of(piece)).free = 0);
            return;
        }
        let (mut listed, mut lists, mut dropped) = (&raw const END, std::ptr::null::<Free>(), 0);
        let mut close = |list: *const Free| {
            let second = (*list).next.cast_mut();
            if std::ptr::eq(second, &raw const END) {
                // One piece alone makes no list, so this thread keeps it. What its chunk counts starts anew with the next
                // look, as that of the listed pieces does below: a count left here would have that one take a chunk out
                // of use while a piece of it is used.
                (*head_of(list)).free = 0;
                BINS.with(|bins| {
                    let next = bins[index].free.get();
                    list.cast_mut().write(Free { next, count: (*next).count + 1 });
                    bins[index].free.set(list);
                });
                LISTED.fetch_sub(size_of_bin(index), Ordering::Relaxed);
            } else {
                (*second).count = lists as usize;
                lists = list;
            }
        };
        let mut empty = EMPTY.lock();
        each(handed.0, &mut |piece| {
            let head = head_of(piece);
            if (*head).pieces != 0 && (*head).free >= (*head).pieces {
                // Its first piece here takes the chunk out of use, and the others are counted down with it.
                dropped += 1;
                if (*head).free == (*head).pieces {
                    (*head).next = empty.0;
                    empty.0 = head;
                }
                (*head).free += 1;
                return;
            }
            let count = (*listed).count + 1;
            piece.cast_mut().write(Free { next: listed, count });
            listed = piece;
            if count >= KEPT / size_of_bin(index) {
                close(std::mem::replace(&mut listed, &raw const END));
            }
        });
        if !std::ptr::eq(listed, &raw const END) {
            close(listed);
        }
        handed.0 = lists;
        each(lists, &mut |piece| (*head_of(piece)).free = 0);
        LISTED.fetch_sub(dropped * size_of_bin(index), Ordering::Relaxed);
    }
}

/// Calls `found` with each piece of the lists, which may change it.
///
/// # Safety
///
/// The lists are this thread's alone.
unsafe fn each(lists: *const Free, found: &mut dyn FnMut(*const Free)) {
    let mut list = lists;
    while !list.is_null() {
        // SAFETY: a list that was handed on has two pieces at least, and the second says where the next list starts.
        let after = unsafe { (*(*list).next).count } as *const Free;
        let mut piece = list;
        while !std::ptr::eq(piece, &raw const END) {
            // SAFETY: a piece of the list, which is read before it changes.
            let next = unsafe { (*piece).next };
            found(piece);
            piece = next;
        }
        list = after;
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "a test stops on an answer it does not get")]
mod tests {
    use super::super::BINS;
    use super::super::END;
    use super::super::Free;
    use super::super::HANDED;
    use super::super::LARGEST;
    use super::super::bin_of;
    use super::super::size_of_bin;
    use super::AREA;
    use super::CHUNK;
    use super::EMPTY;
    use super::HEAD;
    use super::Head;
    use super::LISTED;
    use super::look_at;
    use std::sync::atomic::Ordering;

    /// Hands the two pieces on as a thread does, and looks at the chunks.
    ///
    /// # Safety
    ///
    /// The pieces are free, and no thread uses them or the list of their size.
    unsafe fn hand_two_and_look(first: *mut Free, second: *mut Free, index: usize) {
        // SAFETY: as the caller says.
        unsafe {
            second.write(Free { next: &raw const END, count: 0 });
            first.write(Free { next: second, count: 2 });
            LISTED.fetch_add(2 * size_of_bin(index), Ordering::Relaxed);
            let mut handed = HANDED[index].lock();
            (*second).count = handed.0 as usize;
            handed.0 = first;
        }
        look_at(index);
    }

    /// Whether the chunk is one of those in no use.
    fn is_empty(chunk: *mut Head) -> bool {
        let empty = EMPTY.lock();
        let mut at = empty.0;
        // SAFETY: a chunk in no use is on the list, which this holds the lock of.
        unsafe {
            while !at.is_null() {
                if at == chunk {
                    return true;
                }
                at = (*at).next;
            }
        }

        false
    }

    /// One piece of a chunk stays in a thread's list alone, with a chunk that is in no use beside it. What the chunk
    /// counted then must not be there at the next look, or a chunk with a piece in use is taken for one in no use.
    #[test]
    fn a_chunk_with_a_piece_in_use_is_not_taken_after_one_of_its_pieces_stayed_alone() {
        std::thread::spawn(|| {
            let index = bin_of(LARGEST);
            let size = size_of_bin(index);
            let (used, alone, first_empty, second_empty);
            {
                let mut area = AREA.lock();
                // The first chunk holds two pieces, one in use, and the others one piece each that is free.
                used = area.chunk(2);
                first_empty = area.chunk(1);
                second_empty = area.chunk(1);
            }
            alone = used.wrapping_byte_add(HEAD + size).cast::<Free>();
            let first_piece = first_empty.wrapping_byte_add(HEAD).cast::<Free>();
            let second_piece = second_empty.wrapping_byte_add(HEAD).cast::<Free>();
            assert!(HEAD + 2 * size <= CHUNK);
            // SAFETY: the pieces are in chunks only this test holds, and no thread but this one takes the list of the
            // largest size.
            unsafe {
                hand_two_and_look(alone, first_piece, index);
                assert!(is_empty(first_empty), "a chunk none of whose pieces is in use is found");
                assert!(!is_empty(used));
                // The piece that stayed alone is in this thread's list. It is handed on again with another.
                BINS.with(|bins| {
                    assert!(std::ptr::eq(bins[index].free.get(), alone), "one piece alone stays in the thread's list");
                    bins[index].free.set(&raw const END);
                });
                hand_two_and_look(alone, second_piece, index);
            }
            assert!(is_empty(second_empty), "a chunk none of whose pieces is in use is found");
            assert!(!is_empty(used), "a chunk with a piece in use is not taken as one in no use");
        })
        .join()
        .unwrap();
    }
}
