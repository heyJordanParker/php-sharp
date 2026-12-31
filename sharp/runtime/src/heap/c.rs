//! What C allocates with in a program on musl, whose own allocator would be one more in it. Each memory says before it
//! starts where the whole starts and how many bytes it has.

use std::alloc::GlobalAlloc;
use std::alloc::Layout;
use std::ffi::c_int;
use std::ffi::c_void;
use std::ptr::null_mut;

use super::Heap;

/// What stands before the memory.
#[repr(C)]
struct Head {
    whole: *mut u8,
    size: usize,
}

const HEAD: usize = size_of::<Head>();

/// The layout of a whole of so many bytes.
fn layout(size: usize) -> Option<Layout> {
    Layout::from_size_align(size, 16).ok()
}

fn head_of(memory: *mut c_void) -> *mut Head {
    memory.cast::<Head>().wrapping_sub(1)
}

/// The memory within the whole of `size` bytes, which starts at a multiple of `align`.
///
/// # Safety
///
/// The whole is new, and has the head and up to `align` bytes more than the memory.
unsafe fn within(whole: *mut u8, size: usize, align: usize) -> *mut c_void {
    if whole.is_null() {
        return null_mut();
    }
    let start = whole.wrapping_add(HEAD);
    let memory = start.wrapping_add(start.addr().next_multiple_of(align) - start.addr()).cast();
    // SAFETY: the caller's contract above.
    unsafe { head_of(memory).write(Head { whole, size }) };

    memory
}

fn allocate(size: usize, align: usize, zeros: bool) -> *mut c_void {
    let more = if align > 16 { HEAD + align } else { HEAD };
    let Some(whole) = size.checked_add(more).and_then(layout) else {
        return null_mut();
    };
    // SAFETY: the whole has room for the head and the memory, wherever that starts.
    unsafe {
        let start = if zeros { Heap.alloc_zeroed(whole) } else { Heap.alloc(whole) };

        within(start, whole.size(), align.max(16))
    }
}

/// C's `malloc`.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn malloc(size: usize) -> *mut c_void {
    allocate(size, 16, false)
}

/// C's `calloc`.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn calloc(count: usize, size: usize) -> *mut c_void {
    count.checked_mul(size).map_or(null_mut(), |size| allocate(size, 16, true))
}

/// C's `free`.
///
/// # Safety
///
/// The memory is null, or one of these functions gave it and nothing reads or writes it after this.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub unsafe extern "C" fn free(memory: *mut c_void) {
    if memory.is_null() {
        return;
    }
    // SAFETY: the caller's contract above.
    unsafe {
        let head = head_of(memory).read();
        if let Some(whole) = layout(head.size) {
            Heap.dealloc(head.whole, whole);
        }
    }
}

/// C's `realloc`.
///
/// # Safety
///
/// As [`free`]'s, where it doesn't give null.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub unsafe extern "C" fn realloc(memory: *mut c_void, size: usize) -> *mut c_void {
    if memory.is_null() {
        return malloc(size);
    }
    // SAFETY: the caller's contract above.
    unsafe {
        let head = head_of(memory).read();
        let before = memory.addr() - head.whole.addr();
        let (Some(old), Some(new)) = (layout(head.size), size.checked_add(HEAD).and_then(layout)) else {
            return null_mut();
        };
        if before == HEAD {
            return within(Heap.realloc(head.whole, old, new.size()), new.size(), 16);
        }
        let moved = malloc(size);
        if !moved.is_null() {
            moved.cast::<u8>().copy_from_nonoverlapping(memory.cast(), size.min(head.size - before));
            free(memory);
        }

        moved
    }
}

/// C's `aligned_alloc`, whose first parameter is a power of two.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn aligned_alloc(align: usize, size: usize) -> *mut c_void {
    allocate(size, align, false)
}

/// Unix's `memalign`.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn memalign(align: usize, size: usize) -> *mut c_void {
    allocate(size, align, false)
}

/// Unix's `posix_memalign`.
///
/// # Safety
///
/// There is a pointer at `given`.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub unsafe extern "C" fn posix_memalign(given: *mut *mut c_void, align: usize, size: usize) -> c_int {
    let memory = allocate(size, align, false);
    if memory.is_null() {
        return libc::ENOMEM;
    }
    // SAFETY: the caller's contract above.
    unsafe { given.write(memory) };

    0
}

/// How many bytes the memory has.
///
/// # Safety
///
/// One of these functions gave it.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub unsafe extern "C" fn malloc_usable_size(memory: *mut c_void) -> usize {
    if memory.is_null() {
        return 0;
    }
    // SAFETY: the caller's contract above.
    let head = unsafe { head_of(memory).read() };

    head.size - (memory.addr() - head.whole.addr())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_starts_where_c_asked_for_it() {
        let posix = |align: usize, size: usize| {
            let mut memory = null_mut();
            // SAFETY: there is a pointer to write.
            assert_eq!(unsafe { posix_memalign(&raw mut memory, align, size) }, 0);

            memory
        };
        let ways: [&dyn Fn(usize, usize) -> *mut c_void; 3] =
            [&|align, size| memalign(align, size), &|align, size| aligned_alloc(align, size), &posix];
        for (align, way) in [16, 64, 4096].into_iter().flat_map(|align| ways.map(|way| (align, way))) {
            let memory = way(align, 100);
            assert_eq!(memory.addr() % align, 0);
            // SAFETY: the memory has room for so many bytes, and is not used after its end.
            unsafe {
                assert!(malloc_usable_size(memory) >= 100);
                memory.write_bytes(7, 100);
                let larger = realloc(memory, 100_000).cast::<u8>();
                assert_eq!(std::slice::from_raw_parts(larger, 100), [7; 100]);
                free(larger.cast());
            }
        }
    }

    #[test]
    fn memory_that_c_counts_holds_zeros() {
        for count in [1, 300, 70_000, 3_000_000] {
            let memory = calloc(count, 2).cast::<u8>();
            // SAFETY: as above.
            unsafe {
                assert!(std::slice::from_raw_parts(memory, count * 2).iter().all(|&byte| byte == 0));
                free(memory.cast());
            }
        }
        assert!(calloc(usize::MAX, 2).is_null());
    }
}
