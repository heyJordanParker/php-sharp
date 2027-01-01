//! The memory of a program in WebAssembly: compiled code's objects and all that Rust allocates.
//!
//! Whoever frees memory says its size, so a piece has no header. The free pieces of each size are in a list, and a new
//! one is cut from the end of the memory, which grows. What is freed at the end is cut from again, and memory there
//! grows where it is. A size with no free piece takes a part of a larger one before the memory grows.

#![expect(clippy::multiple_unsafe_ops_per_block, reason = "the reads and writes of one piece are safe for one reason")]
#![expect(clippy::cast_ptr_alignment, reason = "a piece starts at a multiple of 8")]

use std::alloc::GlobalAlloc;
use std::alloc::Layout;
use std::arch::wasm32::memory_grow;
use std::arch::wasm32::memory_size;
use std::cell::Cell;
use std::ptr::null_mut;

/// The sizes up to this one are each a multiple of 8, and eight for each doubling above it.
const SMALL: usize = 512;

/// How many sizes there are.
const SIZES: usize = 64 + 8 * 22;

/// A page of WebAssembly's memory.
const PAGE: usize = 64 * 1024;

/// What the memory starts at a multiple of, where the size is one too.
const WHOLE: usize = 16;

struct State {
    /// The first free piece of each size, whose first word is where the next one is.
    free: [Cell<*mut u8>; SIZES],
    /// Which of the lists hold a piece, a bit each.
    listed: [Cell<u64>; SIZES.div_ceil(64)],
    /// Where the memory that was never cut starts, 0 before the first piece.
    top: Cell<usize>,
    /// The highest that was.
    most: Cell<usize>,
}

// SAFETY: a module runs one thread.
unsafe impl Sync for State {}

static STATE: State = State {
    free: [const { Cell::new(null_mut()) }; SIZES],
    listed: [const { Cell::new(0) }; SIZES.div_ceil(64)],
    top: Cell::new(0),
    most: Cell::new(0),
};

unsafe extern "C" {
    /// Where the memory the linker lays out ends.
    static __heap_base: u8;
}

fn base() -> usize {
    (&raw const __heap_base).addr().next_multiple_of(WHOLE)
}

/// Which list holds pieces for `size` bytes.
#[inline(always)]
const fn bin_of(size: usize) -> usize {
    if size <= SMALL {
        return if size == 0 { 0 } else { (size - 1) / 8 };
    }
    // The highest bit of what is below the size says which doubling it is in, and the next three where in it.
    let top = (size - 1).ilog2() as usize;

    64 + (top - 9) * 8 + (((size - 1) >> (top - 3)) & 7)
}

/// The bytes of each piece of a list.
#[inline(always)]
const fn size_of_bin(bin: usize) -> usize {
    if bin < 64 {
        return (bin + 1) * 8;
    }
    let (doubling, part) = ((bin - 64) / 8, (bin - 64) % 8);

    (8 + part + 1) << (doubling + 6)
}

/// Whether a piece of `size` bytes has room for `wanted`, and goes back to the same list with either size.
#[inline]
pub(crate) const fn has_room(size: usize, wanted: usize) -> bool {
    bin_of(size) == bin_of(wanted)
}

impl State {
    fn first(&self, bin: usize) -> Option<*mut u8> {
        let first = self.free[bin].get();
        if first.is_null() {
            return None;
        }
        // SAFETY: a list's piece is free, and holds where the next one is.
        let next = unsafe { first.cast::<*mut u8>().read() };
        self.free[bin].set(next);
        if next.is_null() {
            self.listed[bin / 64].set(self.listed[bin / 64].get() & !(1 << (bin % 64)));
        }

        Some(first)
    }

    fn put(&self, piece: *mut u8, bin: usize) {
        // SAFETY: a piece has room for a word, and whoever gives it up reads it no more.
        unsafe { piece.cast::<*mut u8>().write(self.free[bin].get()) };
        self.free[bin].set(piece);
        self.listed[bin / 64].set(self.listed[bin / 64].get() | (1 << (bin % 64)));
    }

    /// Lists the bytes from `start` on, a multiple of 8 of them, as the largest pieces they hold.
    fn put_all(&self, mut start: usize, mut size: usize) {
        while size > 0 {
            let mut bin = bin_of(size);
            if size_of_bin(bin) > size {
                bin -= 1;
            }
            let mut piece = size_of_bin(bin);
            // A piece for a size that is a multiple of 16 starts at one.
            if !start.is_multiple_of(WHOLE) && piece.is_multiple_of(WHOLE) {
                (bin, piece) = (0, 8);
            }
            self.put(start as *mut u8, bin);
            start += piece;
            size -= piece;
        }
    }

    /// The smallest free piece that is twice as large or more, cut to the size.
    fn part(&self, bin: usize) -> Option<*mut u8> {
        let size = size_of_bin(bin);
        let from = bin_of(size * 2 + 8);
        let mut word = from / 64;
        let mut bits = self.listed.get(word)?.get() & (u64::MAX << (from % 64));
        while bits == 0 {
            word += 1;
            bits = self.listed.get(word)?.get();
        }
        let larger = word * 64 + bits.trailing_zeros() as usize;
        let piece = self.first(larger)?;
        let (start, whole) = (piece.addr(), size_of_bin(larger));
        let given = if size.is_multiple_of(WHOLE) { start.next_multiple_of(WHOLE) } else { start };
        self.put_all(start, given - start);
        self.put_all(given + size, start + whole - given - size);

        Some(given as *mut u8)
    }

    /// Makes the memory reach `end`, and says whether the host gave it.
    fn reach(&self, end: usize) -> bool {
        let has = memory_size(0) * PAGE;
        if end > has {
            let least = (end - has).div_ceil(PAGE);
            // A program that grows asks less often the more it holds.
            if memory_grow(0, least.max(has / PAGE / 8)) == usize::MAX && memory_grow(0, least) == usize::MAX {
                return false;
            }
        }
        self.top.set(end);
        self.most.set(self.most.get().max(end));

        true
    }

    /// A piece no list holds.
    #[cold]
    #[inline(never)]
    fn cut(&self, bin: usize) -> *mut u8 {
        if let Some(part) = self.part(bin) {
            return part;
        }
        let size = size_of_bin(bin);
        let top = if self.top.get() == 0 { base() } else { self.top.get() };
        let start = if size.is_multiple_of(WHOLE) { top.next_multiple_of(WHOLE) } else { top };
        let end = start.checked_add(size).filter(|&end| isize::try_from(end).is_ok());
        if !end.is_some_and(|end| self.reach(end)) {
            return null_mut();
        }
        self.put_all(top, start - top);

        start as *mut u8
    }

    #[inline]
    fn take(&self, size: usize) -> *mut u8 {
        let bin = bin_of(size);

        self.first(bin).unwrap_or_else(|| self.cut(bin))
    }

    #[inline]
    fn give(&self, piece: *mut u8, size: usize) {
        let bin = bin_of(size);
        if bin >= 64 && piece.addr() + size_of_bin(bin) == self.top.get() {
            self.top.set(piece.addr());
            return;
        }
        self.put(piece, bin);
    }
}

/// The bytes the program holds, and the most it held, which counts what was free then.
pub(crate) fn held() -> (usize, usize) {
    let from = base();
    let mut free = 0;
    for (bin, first) in STATE.free.iter().enumerate() {
        let mut piece = first.get();
        while !piece.is_null() {
            free += size_of_bin(bin);
            // SAFETY: a list's piece is free, and holds where the next one is.
            piece = unsafe { piece.cast::<*mut u8>().read() };
        }
    }

    (STATE.top.get().saturating_sub(from + free), STATE.most.get().saturating_sub(from))
}

/// Large memory whose bytes its last reader goes through once. A module's memory never shrinks, so nothing is given
/// back before it is freed.
pub(crate) struct Passing;

impl Passing {
    /// # Safety
    ///
    /// Any bytes do.
    pub(crate) unsafe fn new(_bytes: &[u8]) -> Self {
        Self
    }

    #[inline]
    #[expect(
        clippy::unused_self,
        clippy::needless_pass_by_ref_mut,
        reason = "a native program's reader keeps where it is"
    )]
    pub(crate) fn pass(&mut self, _next: *const u8) {}
}

/// What Rust allocates with.
pub(crate) struct Heap;

/// The bytes a piece has for the layout, which starts at a multiple of 16 where the layout asks for more than 8. One that
/// asks for more than 16 has room to start later, and for where the piece starts.
#[inline(always)]
const fn room(layout: Layout) -> usize {
    match layout.align() {
        ..=8 => layout.size(),
        WHOLE => layout.size().next_multiple_of(WHOLE),
        more => layout.size().next_multiple_of(WHOLE).saturating_add(more),
    }
}

// SAFETY: each piece is in one place at a time: a list, or its holder's hands.
unsafe impl GlobalAlloc for Heap {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let piece = STATE.take(room(layout));
        if layout.align() <= WHOLE || piece.is_null() {
            return piece;
        }
        let start = (piece.addr() + 1).next_multiple_of(layout.align()) as *mut u8;
        // SAFETY: a piece starts at a multiple of 16, so there are as many bytes or more before what the layout gets.
        unsafe { start.cast::<*mut u8>().sub(1).write(piece) };

        start
    }

    #[inline]
    unsafe fn dealloc(&self, memory: *mut u8, layout: Layout) {
        let piece = if layout.align() <= WHOLE {
            memory
        } else {
            // SAFETY: `alloc` wrote where the piece starts there.
            unsafe { memory.cast::<*mut u8>().sub(1).read() }
        };
        STATE.give(piece, room(layout));
    }

    #[inline]
    unsafe fn realloc(&self, memory: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: the alignment is one a layout had, and the caller's size fits it.
        let wanted = unsafe { Layout::from_size_align_unchecked(size, layout.align()) };
        let (old, new) = (bin_of(room(layout)), bin_of(room(wanted)));
        if old == new {
            return memory;
        }
        let whole = layout.align() <= WHOLE;
        // What is at the end grows and shrinks where it is.
        if whole
            && memory.addr() + size_of_bin(old) == STATE.top.get()
            && size_of_bin(new) % WHOLE == size_of_bin(old) % WHOLE
            && STATE.reach(memory.addr() + size_of_bin(new))
        {
            return memory;
        }
        // SAFETY: the caller's contract.
        let moved = unsafe { self.alloc(wanted) };
        if !moved.is_null() {
            // SAFETY: both have room for the smaller of the sizes, and the caller gives the old one up.
            unsafe {
                moved.copy_from_nonoverlapping(memory, layout.size().min(size));
                self.dealloc(memory, layout);
            }
        }

        moved
    }
}

/// Memory for an object of `size` bytes, which holds anything. A program with no memory left ends.
#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn sharp_allocate(size: usize) -> *mut u8 {
    let memory = STATE.take(size);
    if memory.is_null() {
        crate::throw::sharp_out_of_memory();
    }

    memory
}

/// Takes back the memory of an object of `size` bytes.
///
/// # Safety
///
/// [`sharp_allocate`] gave it for as many bytes, and nothing reads or writes it after this.
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "C" fn sharp_free(object: *mut u8, size: usize) {
    STATE.give(object, size);
}
