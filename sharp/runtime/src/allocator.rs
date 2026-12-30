//! Where Rust's allocations come from: mimalloc, and for the largest ones the system itself.
//!
//! A buffer of many megabytes that grows by a copy holds the old one and the new one at once. Linux moves the pages of a
//! mapping instead, so a list, a map or a text that grows takes the memory of what it holds, and no time to copy it.

use std::alloc::GlobalAlloc;
use std::alloc::Layout;
use std::ffi::c_void;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

use mimalloc::MiMalloc;

unsafe extern "C" {
    fn mi_malloc(size: usize) -> *mut c_void;
    fn mi_zalloc(size: usize) -> *mut c_void;
    fn mi_realloc(memory: *mut c_void, size: usize) -> *mut c_void;
    fn mi_free(memory: *mut c_void);
    fn mi_good_size(size: usize) -> usize;
    fn mi_usable_size(memory: *const c_void) -> usize;
}

/// The size a small allocation of `size` bytes is asked for with, where what frees it does not know that size: the one
/// of the block it gets where a web program counts what it holds, and else any, as mimalloc knows its blocks.
#[inline]
pub(crate) fn whole(size: usize) -> usize {
    if !cfg!(feature = "budget") {
        return size;
    }
    // SAFETY: the call reads a table of mimalloc's.
    unsafe { mi_good_size(size) }
}

/// The size to free a small block with that was asked for with the [`whole`] one.
///
/// # Safety
///
/// The allocator gave the block, and nothing freed it.
#[inline]
pub(crate) unsafe fn size_of_block(memory: *const u8) -> usize {
    if !cfg!(feature = "budget") {
        return ALIGNED;
    }
    // SAFETY: the caller's contract above.
    unsafe { mi_usable_size(memory.cast()) }
}

/// The size from which an allocation is a mapping of its own.
const MAPPED: usize = 1 << 20;

/// The alignment mimalloc gives every block. sharp/mago/.cargo/config.toml builds it so, which leaves 8 bytes less of
/// an object unused than its own 16 would.
const ALIGNED: usize = 8;

/// The bytes of every mapping, and the most they were.
static HELD: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(0);

/// The size from which a block that grew out of its place gives its pages back at once. mimalloc keeps them for a while,
/// so a buffer that doubled up to a megabyte would hold another one of nothing.
const LEFT: usize = 1 << 17;

pub(crate) struct Allocator;

/// The bytes the mappings hold, and the most they held.
pub(crate) fn mapped() -> (usize, usize) {
    (HELD.load(Ordering::Relaxed), MOST.load(Ordering::Relaxed))
}

/// Counts a mapping of `new` bytes in place of one of `old`.
fn count(memory: *mut u8, old: usize, new: usize) -> *mut u8 {
    if !memory.is_null() {
        let held = HELD.fetch_add(new.wrapping_sub(old), Ordering::Relaxed).wrapping_add(new.wrapping_sub(old));
        MOST.fetch_max(held, Ordering::Relaxed);
    }

    memory
}

fn is_mapped(layout: Layout) -> bool {
    cfg!(target_os = "linux") && layout.size() >= MAPPED && layout.align() <= 4096
}

fn is_plain(layout: Layout) -> bool {
    layout.align() <= ALIGNED
}

#[cfg(target_os = "linux")]
fn map(size: usize) -> *mut u8 {
    let protection = libc::PROT_READ | libc::PROT_WRITE;
    let flags = libc::MAP_PRIVATE | libc::MAP_ANONYMOUS;
    // SAFETY: a new mapping touches no memory the program has.
    let memory = unsafe { libc::mmap(std::ptr::null_mut(), size, protection, flags, -1, 0) };

    if memory == libc::MAP_FAILED { std::ptr::null_mut() } else { memory.cast() }
}

#[cfg(target_os = "linux")]
unsafe fn unmap(memory: *mut u8, size: usize) {
    // SAFETY: the caller gives a mapping of the size, which nothing reads any more.
    unsafe { libc::munmap(memory.cast(), size) };
}

#[cfg(target_os = "linux")]
unsafe fn remap(memory: *mut u8, size: usize, new: usize) -> *mut u8 {
    // SAFETY: the caller gives a mapping of the size, and names it no more.
    let memory = unsafe { libc::mremap(memory.cast(), size, new, libc::MREMAP_MAYMOVE) };

    if memory == libc::MAP_FAILED { std::ptr::null_mut() } else { memory.cast() }
}

#[cfg(not(target_os = "linux"))]
fn map(_: usize) -> *mut u8 {
    std::ptr::null_mut()
}

#[cfg(not(target_os = "linux"))]
unsafe fn unmap(_: *mut u8, _: usize) {}

#[cfg(not(target_os = "linux"))]
unsafe fn remap(_: *mut u8, _: usize, _: usize) -> *mut u8 {
    std::ptr::null_mut()
}

/// Has the system take back the whole pages of the block, whose bytes nothing reads any more.
#[cfg(target_os = "linux")]
unsafe fn give_back(memory: *mut u8, size: usize) {
    let before = memory.align_offset(PAGE);
    let whole = size.saturating_sub(before) / PAGE * PAGE;
    // SAFETY: the caller gives a block of the size, and the pages are inside it.
    unsafe { libc::madvise(memory.wrapping_add(before).cast(), whole, libc::MADV_DONTNEED) };
}

#[cfg(target_os = "linux")]
const PAGE: usize = 4096;

#[cfg(not(target_os = "linux"))]
unsafe fn give_back(_: *mut u8, _: usize) {}

impl Allocator {
    /// Moves a block of mimalloc's to one of the `new` layout, which is larger, unless it has the room.
    ///
    /// # Safety
    ///
    /// As [`GlobalAlloc::realloc`].
    unsafe fn leave(&self, memory: *mut u8, layout: Layout, new: Layout) -> *mut u8 {
        // SAFETY: mimalloc gave the block.
        if !is_mapped(new) && unsafe { mi_usable_size(memory.cast()) } >= new.size() {
            return memory;
        }
        // SAFETY: the caller's contract.
        let moved = unsafe { self.alloc(new) };
        if !moved.is_null() {
            // SAFETY: the new block is the larger one.
            unsafe { moved.copy_from_nonoverlapping(memory, layout.size()) };
            // SAFETY: the block is copied, and has its size at least.
            unsafe { give_back(memory, layout.size()) };
            // SAFETY: the caller's contract.
            unsafe { self.dealloc(memory, layout) };
        }

        moved
    }
}

// SAFETY: each block comes from mimalloc or from a mapping, which its layout tells apart when it goes back.
unsafe impl GlobalAlloc for Allocator {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if is_mapped(layout) {
            return count(map(layout.size()), 0, layout.size());
        }
        if is_plain(layout) {
            // SAFETY: mimalloc takes any size.
            return unsafe { mi_malloc(layout.size()) }.cast();
        }
        // SAFETY: the caller's contract.
        unsafe { MiMalloc.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if is_mapped(layout) {
            return count(map(layout.size()), 0, layout.size());
        }
        if is_plain(layout) {
            // SAFETY: mimalloc takes any size.
            return unsafe { mi_zalloc(layout.size()) }.cast();
        }
        // SAFETY: the caller's contract.
        unsafe { MiMalloc.alloc_zeroed(layout) }
    }

    #[inline]
    unsafe fn dealloc(&self, memory: *mut u8, layout: Layout) {
        if is_mapped(layout) {
            // SAFETY: the caller's contract, and a block of this layout is a mapping.
            unsafe { unmap(count(memory, layout.size(), 0), layout.size()) };
        } else {
            // SAFETY: the caller's contract, and mimalloc gave any other block.
            unsafe { mi_free(memory.cast()) };
        }
    }

    unsafe fn realloc(&self, memory: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: the caller gives a size that is one of a layout with this alignment.
        let new = unsafe { Layout::from_size_align_unchecked(size, layout.align()) };
        match (is_mapped(layout), is_mapped(new)) {
            // SAFETY: the caller's contract, and the block is a mapping.
            (true, true) => unsafe { count(remap(memory, layout.size(), size), layout.size(), size) },
            // SAFETY: the caller's contract.
            (false, _) if size > layout.size() && layout.size() >= LEFT => unsafe { self.leave(memory, layout, new) },
            // SAFETY: the caller's contract, and mimalloc gave the block.
            (false, false) if is_plain(layout) && is_plain(new) => unsafe { mi_realloc(memory.cast(), size) }.cast(),
            // SAFETY: as above.
            (false, false) => unsafe { MiMalloc.realloc(memory, layout, size) },
            _ => {
                // SAFETY: the caller's contract.
                let moved = unsafe { self.alloc(new) };
                if !moved.is_null() {
                    // SAFETY: both blocks hold the smaller size.
                    unsafe { moved.copy_from_nonoverlapping(memory, layout.size().min(size)) };
                    // SAFETY: the caller's contract.
                    unsafe { self.dealloc(memory, layout) };
                }

                moved
            }
        }
    }
}
