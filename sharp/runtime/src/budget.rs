//! The memory a web program holds, counted against its `heap-hard-limit`.
//!
//! Rust's allocations count through [`Counted`], and compiled code's objects through [`sharp_budget_malloc`] and
//! [`sharp_budget_free`].

use std::alloc::{GlobalAlloc, Layout};
use std::cell::Cell;
use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicIsize, AtomicUsize, Ordering};

use crate::allocator::Allocator;
use crate::allocator::is_mapped;

unsafe extern "C" {
    fn mi_malloc(size: usize) -> *mut c_void;
    fn mi_zalloc(size: usize) -> *mut c_void;
    fn mi_free(memory: *mut c_void);
    fn mi_usable_size(memory: *const c_void) -> usize;
}

/// The bytes a thread holds back before it adds them to [`HELD`], which every thread writes.
const STEP: isize = 64 * 1024;

static HELD: AtomicIsize = AtomicIsize::new(0);

static LIMIT: AtomicUsize = AtomicUsize::new(usize::MAX);

static EXHAUSTED: OnceLock<fn()> = OnceLock::new();

thread_local! {
    static PENDING: Cell<isize> = const { Cell::new(0) };
}

/// Calls `exhausted` on each thread that allocates while the process holds more than `limit` bytes. `exhausted` must
/// not allocate.
pub fn limit_to(limit: usize, exhausted: fn()) {
    let _ = EXHAUSTED.set(exhausted);
    LIMIT.store(limit, Ordering::Relaxed);
}

/// The memory a program that sets no `heap-hard-limit` may hold: three quarters of the container's limit, cgroup v2's
/// `memory.max`, when it holds a number, else three quarters of the machine's memory.
#[must_use]
pub fn share() -> usize {
    let container = std::fs::read_to_string("/sys/fs/cgroup/memory.max").ok();
    if let Some(bytes) = container.and_then(|text| text.trim().parse::<usize>().ok()) {
        return bytes / 4 * 3;
    }
    // SAFETY: `sysconf` reads a setting of the system.
    let pages = unsafe { libc::sysconf(libc::_SC_PHYS_PAGES) };
    // SAFETY: as above.
    let size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };

    usize::try_from(pages).unwrap_or(0).saturating_mul(usize::try_from(size).unwrap_or(0)) / 4 * 3
}

/// Adds `change` bytes to what the process holds.
fn count(change: isize) {
    PENDING.with(|pending| {
        let held_back = pending.get().saturating_add(change);
        if held_back.saturating_abs() < STEP {
            pending.set(held_back);
            return;
        }
        pending.set(0);
        let held = HELD.fetch_add(held_back, Ordering::Relaxed).saturating_add(held_back);
        if change > 0
            && usize::try_from(held).is_ok_and(|held| held > LIMIT.load(Ordering::Relaxed))
            && let Some(exhausted) = EXHAUSTED.get()
        {
            exhausted();
        }
    });
}

fn signed(size: usize) -> isize {
    isize::try_from(size).unwrap_or(isize::MAX)
}

/// The bytes of the block, which the allocator knows best: a list's object may be freed by less than its size.
fn held(memory: *mut u8, layout: Layout) -> isize {
    if memory.is_null() {
        return 0;
    }
    if is_mapped(layout) {
        return signed(layout.size());
    }

    // SAFETY: mimalloc gave every block that is no mapping.
    signed(unsafe { mi_usable_size(memory.cast()) })
}

/// The allocator, counting what it holds.
pub(crate) struct Counted;

// SAFETY: each call is the allocator's own, and counting touches no memory it gave.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's contract.
        let memory = unsafe { Allocator.alloc(layout) };
        count(held(memory, layout));

        memory
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's contract.
        let memory = unsafe { Allocator.alloc_zeroed(layout) };
        count(held(memory, layout));

        memory
    }

    unsafe fn dealloc(&self, memory: *mut u8, layout: Layout) {
        count(-held(memory, layout));
        // SAFETY: the caller's contract.
        unsafe { Allocator.dealloc(memory, layout) }
    }

    unsafe fn realloc(&self, memory: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let before = held(memory, layout);
        // SAFETY: the caller's contract.
        let moved = unsafe { Allocator.realloc(memory, layout, size) };
        if !moved.is_null() {
            // SAFETY: the caller gives a size that is one of a layout with this alignment.
            count(held(moved, unsafe { Layout::from_size_align_unchecked(size, layout.align()) }) - before);
        }

        moved
    }
}

/// Counts what mimalloc just gave.
fn counted(memory: *mut c_void) -> *mut c_void {
    if !memory.is_null() {
        // SAFETY: mimalloc just gave it.
        count(signed(unsafe { mi_usable_size(memory) }));
    }

    memory
}

/// Memory for an object of a web program's compiled code.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_budget_malloc(size: usize) -> *mut c_void {
    // SAFETY: mimalloc gives null for what it can't hold.
    counted(unsafe { mi_malloc(size) })
}

/// As [`sharp_budget_malloc`], with every byte zero.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_budget_zalloc(size: usize) -> *mut c_void {
    // SAFETY: mimalloc gives null for what it can't hold.
    counted(unsafe { mi_zalloc(size) })
}

/// Frees what [`sharp_budget_malloc`] gave.
///
/// # Safety
///
/// `memory` is null, or [`sharp_budget_malloc`] gave it and nothing freed it since.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_budget_free(memory: *mut c_void) {
    if !memory.is_null() {
        // SAFETY: the caller's contract above.
        count(-signed(unsafe { mi_usable_size(memory) }));
        // SAFETY: the caller's contract above.
        unsafe { mi_free(memory) }
    }
}
