//! Rust's allocations, which mimalloc answers.

use std::alloc::GlobalAlloc;
use std::alloc::Layout;
use std::ffi::c_void;

use mimalloc::MiMalloc;

/// The alignment of every block that is no smaller: `MI_MAX_ALIGN_SIZE`, which is C's own `max_align_t`.
const ALIGNED: usize = 16;

unsafe extern "C" {
    fn mi_malloc(size: usize) -> *mut c_void;
    fn mi_zalloc(size: usize) -> *mut c_void;
    fn mi_realloc(memory: *mut c_void, size: usize) -> *mut c_void;
}

/// Whether mimalloc aligns a block of this layout with no word of it. Its functions for an alignment of the caller's own
/// take about twice as long, and mimalloc's crate calls them for every block.
#[inline]
const fn is_aligned(layout: Layout, size: usize) -> bool {
    layout.align() <= ALIGNED && size >= layout.align()
}

/// mimalloc, by the shortest way for each block.
pub(crate) struct Heap;

// SAFETY: each call is mimalloc's own, for the size and at least the alignment the caller asks for.
unsafe impl GlobalAlloc for Heap {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if is_aligned(layout, layout.size()) {
            // SAFETY: mimalloc takes any size.
            return unsafe { mi_malloc(layout.size()) }.cast();
        }
        // SAFETY: the caller's contract.
        unsafe { MiMalloc.alloc(layout) }
    }

    #[inline]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if is_aligned(layout, layout.size()) {
            // SAFETY: mimalloc takes any size.
            return unsafe { mi_zalloc(layout.size()) }.cast();
        }
        // SAFETY: the caller's contract.
        unsafe { MiMalloc.alloc_zeroed(layout) }
    }

    #[inline]
    unsafe fn dealloc(&self, memory: *mut u8, layout: Layout) {
        // SAFETY: the caller's contract.
        unsafe { MiMalloc.dealloc(memory, layout) }
    }

    #[inline]
    unsafe fn realloc(&self, memory: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if is_aligned(layout, size) {
            // SAFETY: mimalloc gave the block, whichever way it was asked for.
            return unsafe { mi_realloc(memory.cast(), size) }.cast();
        }
        // SAFETY: the caller's contract.
        unsafe { MiMalloc.realloc(memory, layout, size) }
    }
}
