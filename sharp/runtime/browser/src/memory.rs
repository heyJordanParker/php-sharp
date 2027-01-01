//! The page's memory. Each 64 KB page of WebAssembly's memory holds blocks of one size, so a block needs no header, and
//! `free` finds its size by its page. A page has one thread, so nothing is locked.

use std::alloc::GlobalAlloc;
use std::alloc::Layout;
use std::cell::UnsafeCell;
use std::ptr::null_mut;

const PAGE: usize = 1 << 16;
/// The largest block that shares its page with others. A larger one takes whole pages.
const SMALL: usize = 1 << 14;
/// 16 sizes up to 256 bytes, then 4 for each doubling up to [`SMALL`].
const CLASSES: usize = 16 + 6 * 4;
/// What marks the first page of a block of whole pages, with how many it takes.
const RUN: u16 = 1 << 15;

/// Free pages in a row: how many, and the next ones after them in memory.
struct Free {
    pages: usize,
    next: *mut Self,
}

struct State {
    /// The freed blocks of each size, each of which starts with the address of the next.
    freed: [*mut u8; CLASSES],
    /// The rest of the page each size takes new blocks from, which no block was in yet.
    fresh: [(usize, usize); CLASSES],
    /// What each page holds: a size's place and one, or a [`RUN`].
    pages: [u16; 1 << 16],
    runs: *mut Free,
}

struct Memory(UnsafeCell<State>);

// SAFETY: WebAssembly without threads runs one at a time.
unsafe impl Sync for Memory {}

static MEMORY: Memory = Memory(UnsafeCell::new(State {
    freed: [null_mut(); CLASSES],
    fresh: [(0, 0); CLASSES],
    pages: [0; 1 << 16],
    runs: null_mut(),
}));

#[inline(always)]
const fn class_of(size: usize) -> usize {
    if size <= 256 {
        return size.saturating_sub(1) >> 4;
    }
    let last = size - 1;
    let doubling = last.ilog2() as usize;

    16 + (doubling - 8) * 4 + (last >> (doubling - 2) & 3)
}

const fn size_of_class(class: usize) -> usize {
    if class < 16 {
        return (class + 1) << 4;
    }
    let (doubling, step) = ((class - 16) / 4 + 8, (class - 16) % 4);

    (5 + step) << (doubling - 2)
}

#[inline(always)]
fn state() -> *mut State {
    MEMORY.0.get()
}

/// `count` pages in a row, and whether they are still zero.
#[inline(never)]
unsafe fn take_pages(count: usize) -> (*mut u8, bool) {
    // SAFETY: one thread reads and writes the state, and each run lies in pages no block is in.
    unsafe {
        let mut at = &raw mut (*state()).runs;
        while !(*at).is_null() {
            let run = *at;
            if (*run).pages >= count {
                let left = (*run).pages - count;
                if left == 0 {
                    *at = (*run).next;
                } else {
                    let rest = run.cast::<u8>().add(count * PAGE).cast::<Free>();
                    rest.write(Free { pages: left, next: (*run).next });
                    *at = rest;
                }
                return (run.cast(), false);
            }
            at = &raw mut (*run).next;
        }
    }
    let page = core::arch::wasm32::memory_grow::<0>(count);
    if page == usize::MAX {
        return (null_mut(), false);
    }

    (std::ptr::with_exposed_provenance_mut(page * PAGE), true)
}

#[inline(never)]
unsafe fn give_pages(block: *mut u8, mut count: usize) {
    // SAFETY: as in `take_pages`. The runs are in the order of their addresses, so two that touch become one.
    unsafe {
        let mut at = &raw mut (*state()).runs;
        let mut before: *mut Free = null_mut();
        while !(*at).is_null() && (*at).cast::<u8>() < block {
            before = *at;
            at = &raw mut (*before).next;
        }
        let mut next = *at;
        if !next.is_null() && block.add(count * PAGE) == next.cast::<u8>() {
            count += (*next).pages;
            next = (*next).next;
        }
        if !before.is_null() && before.cast::<u8>().add((*before).pages * PAGE) == block {
            (*before).pages += count;
            (*before).next = next;
        } else {
            let run = block.cast::<Free>();
            run.write(Free { pages: count, next });
            *at = run;
        }
    }
}

#[inline(never)]
unsafe fn take_slow(class: usize, zeroed: bool) -> *mut u8 {
    // SAFETY: as in `take_pages`.
    unsafe {
        let (page, zero) = take_pages(1);
        if page.is_null() {
            return page;
        }
        if zeroed && !zero {
            page.write_bytes(0, PAGE);
        }
        let size = size_of_class(class);
        (*state()).pages[page.expose_provenance() / PAGE] = class as u16 + 1;
        // A recycled page is no longer zero, so its blocks are, one by one, where they are asked to be.
        if zero || zeroed {
            (*state()).fresh[class] = (page.expose_provenance() + size, page.expose_provenance() + PAGE);
        } else {
            let mut at = PAGE / size - 1;
            while at > 0 {
                let block = page.add(at * size);
                block.cast::<*mut u8>().write((*state()).freed[class]);
                (*state()).freed[class] = block;
                at -= 1;
            }
        }

        page
    }
}

#[inline(always)]
unsafe fn take(size: usize, zeroed: bool) -> *mut u8 {
    // SAFETY: as in `take_pages`. A freed block holds the address of the next, and a fresh one is zero.
    unsafe {
        if size > SMALL {
            let count = size.div_ceil(PAGE);
            let (block, zero) = take_pages(count);
            if block.is_null() {
                return block;
            }
            (*state()).pages[block.expose_provenance() / PAGE] = RUN | count as u16;
            if zeroed && !zero {
                block.write_bytes(0, size);
            }
            return block;
        }
        let class = class_of(size);
        let block = (*state()).freed[class];
        if !block.is_null() {
            (*state()).freed[class] = block.cast::<*mut u8>().read();
            if zeroed {
                block.write_bytes(0, size);
            }
            return block;
        }
        let (at, end) = (*state()).fresh[class];
        let held = size_of_class(class);
        if at + held <= end {
            (*state()).fresh[class].0 = at + held;
            return std::ptr::with_exposed_provenance_mut(at);
        }

        take_slow(class, zeroed)
    }
}

#[inline(always)]
unsafe fn give(block: *mut u8) {
    // SAFETY: the block is one `take` gave, whose page says how large it is.
    unsafe {
        let held = (*state()).pages[block.expose_provenance() / PAGE];
        if held & RUN != 0 {
            return give_pages(block, (held & !RUN) as usize);
        }
        let class = held as usize - 1;
        block.cast::<*mut u8>().write((*state()).freed[class]);
        (*state()).freed[class] = block;
    }
}

struct Allocator;

#[global_allocator]
static ALLOCATOR: Allocator = Allocator;

// SAFETY: each block is as large as asked and starts at a multiple of 16, the most a value of a page needs, and no two
// share a byte.
unsafe impl GlobalAlloc for Allocator {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's contract.
        unsafe { take(layout.size(), false) }
    }

    #[inline]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's contract.
        unsafe { take(layout.size(), true) }
    }

    #[inline]
    unsafe fn dealloc(&self, block: *mut u8, _: Layout) {
        // SAFETY: the caller's contract.
        unsafe { give(block) }
    }

    #[inline]
    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let fits = |size: usize| if size > SMALL { size.div_ceil(PAGE) + CLASSES } else { class_of(size) };
        if fits(layout.size()) == fits(size) {
            return block;
        }
        // SAFETY: the caller's contract, and the two blocks are apart.
        unsafe {
            let moved = take(size, false);
            if !moved.is_null() {
                moved.copy_from_nonoverlapping(block, layout.size().min(size));
                give(block);
            }

            moved
        }
    }
}

/// The memory of an object compiled code makes, which is zero.
#[unsafe(no_mangle)]
pub extern "C" fn calloc(count: usize, size: usize) -> *mut u8 {
    // SAFETY: any size may be asked for.
    unsafe { take(count * size, true) }
}

/// # Safety
///
/// `calloc` gave `block`, or it is null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn free(block: *mut u8) {
    if !block.is_null() {
        // SAFETY: the caller's contract above.
        unsafe { give(block) };
    }
}

/// Room for the bytes the browser hands to the page, which the page's code frees.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_room(size: usize) -> *mut u8 {
    // SAFETY: any size may be asked for.
    unsafe { take(size.max(1), false) }
}
