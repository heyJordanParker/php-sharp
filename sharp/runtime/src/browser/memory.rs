//! The memory of a page's program: blocks of a few sizes in pages of 8 KiB, and longer runs of pages for what is
//! larger. One thread runs the page, so nothing here locks.

use std::alloc::GlobalAlloc;
use std::alloc::Layout;
use std::arch::wasm32::memory_grow;
use std::arch::wasm32::memory_size;
use std::cell::UnsafeCell;
use std::ptr::NonNull;
use std::ptr::null_mut;

use crate::words::Size;

/// A page starts with its [`Head`], so the page of a block is its address with the low bits cleared.
const PAGE: usize = 8 << 10;
/// How much of a page its head takes, which keeps each block aligned to 16 bytes.
const HEAD: usize = 16;
/// What WebAssembly grows its memory by.
const GROWTH: usize = 64 << 10;
/// The largest block that shares its page.
const LARGEST: usize = 2032;
/// The sizes: each multiple of 16 up to 256, and then four for each doubling.
const CLASSES: usize = 16 + 12;

/// The class of the blocks of a page that holds one run.
const RUN: u32 = u32::MAX;

#[repr(C)]
struct Head {
    /// The class of the page's blocks, or [`RUN`].
    class: u32,
    /// How many pages the run has, or 1.
    pages: u32,
    /// The next free run, by address.
    next: *mut Head,
}

struct Block {
    next: *mut Block,
}

/// The blocks of one class: those given back, and the rest of the last page, which no block was taken from yet.
struct Class {
    free: *mut Block,
    fresh: usize,
    end: usize,
}

struct Heap {
    classes: [Class; CLASSES],
    runs: *mut Head,
}

/// The allocator of the program, whose state only the page's one thread reads.
pub struct Memory(UnsafeCell<Heap>);

// SAFETY: a page's program has one thread.
unsafe impl Sync for Memory {}

#[global_allocator]
static MEMORY: Memory = Memory(UnsafeCell::new(Heap {
    classes: [const { Class { free: null_mut(), fresh: 0, end: 0 } }; CLASSES],
    runs: null_mut(),
}));

/// The class whose blocks hold `size` bytes, which is at most [`LARGEST`].
#[inline]
fn class_of(size: usize) -> usize {
    if size <= 256 {
        return size.saturating_sub(1) >> 4;
    }
    let below = size - 1;
    let top = usize::BITS - 1 - below.leading_zeros();
    // The two bits under the top one choose among the four sizes of the doubling.
    16 + ((top as usize - 8) << 2) + ((below >> (top - 2)) & 3)
}

/// The size of a class's blocks.
#[inline]
fn size_of_class(class: usize) -> usize {
    if class < 16 {
        return (class + 1) << 4;
    }
    let (doubling, step) = ((class - 16) >> 2, (class - 16) & 3);
    let size = (256 << doubling) + ((step + 1) << (6 + doubling));

    size.min(LARGEST)
}

impl Heap {
    /// # Safety
    ///
    /// Nothing else uses the heap.
    #[inline]
    unsafe fn block(&mut self, class: usize) -> *mut u8 {
        let held = &mut self.classes[class];
        if let Some(block) = std::ptr::NonNull::new(held.free) {
            // SAFETY: a free block holds the next.
            held.free = unsafe { block.as_ref() }.next;

            return block.as_ptr().cast();
        }
        let size = size_of_class(class);
        if held.fresh + size <= held.end {
            let block = held.fresh;
            held.fresh += size;

            return std::ptr::with_exposed_provenance_mut(block);
        }

        // SAFETY: the caller's contract.
        unsafe { self.block_of_new_page(class, size) }
    }

    /// # Safety
    ///
    /// Nothing else uses the heap.
    #[cold]
    #[inline(never)]
    unsafe fn block_of_new_page(&mut self, class: usize, size: usize) -> *mut u8 {
        // SAFETY: the caller's contract.
        let page = unsafe { self.run(1) };
        if page.is_null() {
            return null_mut();
        }
        // SAFETY: the run is new.
        unsafe { (*page).class = class as u32 };
        let start = page.expose_provenance() + HEAD;
        let held = &mut self.classes[class];
        held.fresh = start + size;
        held.end = page.expose_provenance() + PAGE;

        std::ptr::with_exposed_provenance_mut(start)
    }

    /// A run of `pages`, the first one free that is as long, cut to it.
    ///
    /// # Safety
    ///
    /// Nothing else uses the heap.
    unsafe fn run(&mut self, pages: usize) -> *mut Head {
        let mut link = &raw mut self.runs;
        loop {
            // SAFETY: the link is the heap's own or a free run's.
            let run = unsafe { *link };
            if run.is_null() {
                break;
            }
            // SAFETY: each run of the list is free, and starts with its head.
            let (held, next) = unsafe { ((*run).pages as usize, (*run).next) };
            if held >= pages {
                // SAFETY: as above.
                unsafe { *link = next };
                if held > pages {
                    let rest = run.wrapping_byte_add(pages * PAGE);
                    // SAFETY: the rest is inside the free run.
                    unsafe { rest.write(Head { class: RUN, pages: (held - pages) as u32, next }) };
                    // SAFETY: as above.
                    unsafe { *link = rest };
                }
                // SAFETY: the run is the caller's now.
                unsafe { run.write(Head { class: RUN, pages: pages as u32, next: null_mut() }) };

                return run;
            }
            // SAFETY: as above.
            link = unsafe { &raw mut (*run).next };
        }
        let bytes = pages * PAGE;
        // A program that holds much grows by an eighth, so that it asks the browser seldom.
        let wanted = bytes.max(memory_size::<0>() * GROWTH / 8).div_ceil(GROWTH);
        let mut grown = memory_grow::<0>(wanted);
        let mut got = wanted;
        if grown == usize::MAX {
            got = bytes.div_ceil(GROWTH);
            grown = memory_grow::<0>(got);
        }
        if grown == usize::MAX {
            return null_mut();
        }
        let start = std::ptr::with_exposed_provenance_mut::<Head>(grown * GROWTH);
        // SAFETY: the memory is new.
        unsafe { start.write(Head { class: RUN, pages: (got * GROWTH / PAGE) as u32, next: null_mut() }) };
        // SAFETY: nothing else has it.
        unsafe { self.give_run(start) };

        // SAFETY: the caller's contract, and a run as long is free now.
        unsafe { self.run(pages) }
    }

    /// Takes a run back, joined with the free ones beside it.
    ///
    /// # Safety
    ///
    /// The caller gives up the run, and nothing else uses the heap.
    unsafe fn give_run(&mut self, run: *mut Head) {
        let mut before: *mut Head = null_mut();
        let mut next = self.runs;
        while !next.is_null() && next < run {
            before = next;
            // SAFETY: each run of the list is free, and starts with its head.
            next = unsafe { (*next).next };
        }
        // SAFETY: the caller gives the run up.
        unsafe { (*run).class = RUN };
        // SAFETY: as above.
        unsafe { (*run).next = next };
        // SAFETY: as above, for both.
        if !next.is_null() && unsafe { end_of(run) } == next {
            // SAFETY: as above.
            unsafe { (*run).pages += (*next).pages };
            // SAFETY: as above.
            unsafe { (*run).next = (*next).next };
        }
        if before.is_null() {
            self.runs = run;
            return;
        }
        // SAFETY: as above.
        if unsafe { end_of(before) } == run {
            // SAFETY: as above.
            unsafe { (*before).pages += (*run).pages };
            // SAFETY: as above.
            unsafe { (*before).next = (*run).next };
        } else {
            // SAFETY: as above.
            unsafe { (*before).next = run };
        }
    }
}

/// # Safety
///
/// `run` starts with its head.
unsafe fn end_of(run: *mut Head) -> *mut Head {
    // SAFETY: the caller's contract.
    run.wrapping_byte_add(unsafe { (*run).pages } as usize * PAGE)
}

#[inline]
fn head_of(block: *mut u8) -> *mut Head {
    block.map_addr(|address| address & !(PAGE - 1)).cast()
}

/// How many pages a run that holds `size` bytes past `offset` has.
fn pages_of(offset: usize, size: usize) -> usize {
    offset.saturating_add(size).div_ceil(PAGE)
}

impl Memory {
    #[inline]
    fn take(&self, size: usize) -> *mut u8 {
        // SAFETY: one thread runs the page, and nothing below calls back.
        let heap = unsafe { &mut *self.0.get() };
        if size <= LARGEST {
            // SAFETY: as above.
            return unsafe { heap.block(class_of(size)) };
        }

        Self::take_run(heap, HEAD, size)
    }

    #[inline(never)]
    fn take_run(heap: &mut Heap, offset: usize, size: usize) -> *mut u8 {
        // SAFETY: the heap is borrowed alone.
        let run = unsafe { heap.run(pages_of(offset, size)) };

        if run.is_null() { null_mut() } else { run.cast::<u8>().wrapping_add(offset) }
    }

    /// # Safety
    ///
    /// The caller gives up `block`, which this gave.
    #[inline]
    unsafe fn give(&self, block: *mut u8) {
        // SAFETY: as in `take`.
        let heap = unsafe { &mut *self.0.get() };
        let page = head_of(block);
        // SAFETY: each block is in a page that starts with its head.
        let class = unsafe { (*page).class };
        if class == RUN {
            // SAFETY: a page of that class holds this one block.
            return unsafe { heap.give_run(page) };
        }
        let held = &mut heap.classes[class as usize];
        // Each block is aligned to 16 bytes.
        #[allow(clippy::cast_ptr_alignment)]
        let block = block.cast::<Block>();
        // SAFETY: the block is free, and holds a pointer at least.
        unsafe { block.write(Block { next: held.free }) };
        held.free = block;
    }

    /// How many bytes the block at `block` has room for.
    ///
    /// # Safety
    ///
    /// This gave `block`, which is live.
    unsafe fn room(block: *mut u8) -> usize {
        let head = head_of(block);
        // SAFETY: as in `give`.
        let (class, pages) = unsafe { ((*head).class, (*head).pages) };
        if class == RUN { pages as usize * PAGE - (block.addr() - head.addr()) } else { size_of_class(class as usize) }
    }
}

// SAFETY: each block is aligned as asked, is no other live block's, and lives until it is given back.
unsafe impl GlobalAlloc for Memory {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.align() > HEAD {
            // SAFETY: as in `take`.
            return Self::take_run(unsafe { &mut *self.0.get() }, layout.align(), layout.size());
        }

        self.take(layout.size())
    }

    unsafe fn dealloc(&self, block: *mut u8, _: Layout) {
        // SAFETY: the caller's contract.
        unsafe { self.give(block) };
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's contract.
        let block = unsafe { self.alloc(layout) };
        if !block.is_null() {
            // SAFETY: the block holds as many bytes.
            unsafe { block.write_bytes(0, layout.size()) };
        }

        block
    }

    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: the caller's contract.
        let room = unsafe { Self::room(block) };
        if size <= room && (size > room / 2 || room <= 256) {
            return block;
        }
        // SAFETY: the alignment is a layout's own, and the caller's size is one too.
        let taken = unsafe { self.alloc(Layout::from_size_align_unchecked(size, layout.align())) };
        if !taken.is_null() {
            // SAFETY: both blocks hold as many bytes, and are two.
            unsafe { taken.copy_from_nonoverlapping(block, layout.size().min(size)) };
            // SAFETY: the caller gives the block up.
            unsafe { self.give(block) };
        }

        taken
    }
}

/// C's `calloc` for compiled code: a block of `count` times `size` zeros.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_allocate(count: Size, size: Size) -> NonNull<u8> {
    let size = count.get().saturating_mul(size.get());
    let Some(held) = NonNull::new(MEMORY.take(size)) else {
        crate::throw::sharp_out_of_memory();
    };
    let block = held.as_ptr();
    if size > 256 {
        // SAFETY: the block holds as many bytes.
        unsafe { block.write_bytes(0, size) };

        return held;
    }
    // Few words are written faster one by one than by a call.
    #[allow(clippy::cast_ptr_alignment)]
    let words = block.cast::<u64>();
    for word in 0..size.div_ceil(16) * 2 {
        // SAFETY: a block's size is a multiple of 16.
        unsafe { words.add(word).write_volatile(0) };
    }

    held
}

/// C's `free` for compiled code, which gives no null.
///
/// # Safety
///
/// The caller gives up `block`, which [`sharp_allocate`] gave.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_free(block: *mut u8) {
    // SAFETY: the caller's contract.
    unsafe { MEMORY.give(block) };
}
