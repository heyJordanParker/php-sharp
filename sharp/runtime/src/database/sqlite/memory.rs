//! The memory of SQLite, which is the program's own: each thread keeps free pieces of every size, so a page and a
//! table that one statement makes and drops cost no call of the kernel, and it counts for the program's limit.

#![expect(clippy::multiple_unsafe_ops_per_block, reason = "the reads and writes of one piece are safe for one reason")]
#![expect(clippy::cast_ptr_alignment, reason = "a piece is aligned to its header")]
use std::alloc::Layout;
use std::alloc::alloc;
use std::alloc::dealloc;
use std::alloc::realloc;
use std::ffi::c_int;
use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::Once;

use libsqlite3_sys as ffi;

/// The bytes before each piece, which hold its size, as SQLite frees one by its place alone.
const HEADER: usize = 16;

/// Gives SQLite this memory. It takes it only before its first use in the process, which `Connection::open` calls this
/// ahead of.
pub(super) fn give() {
    static GIVEN: Once = Once::new();
    GIVEN.call_once(|| {
        let methods = ffi::sqlite3_mem_methods {
            xMalloc: Some(take),
            xFree: Some(free),
            xRealloc: Some(resize),
            xSize: Some(size_of),
            xRoundup: Some(rounded),
            xInit: Some(starts),
            xShutdown: Some(ends),
            pAppData: null_mut(),
        };
        // SAFETY: SQLite copies the methods, and each of its settings is given what it takes. One it refuses, as where
        // something used SQLite already, leaves it as it was.
        unsafe {
            ffi::sqlite3_config(ffi::SQLITE_CONFIG_MALLOC, &raw const methods);
            // It counts its memory behind a lock that every thread takes for each piece.
            ffi::sqlite3_config(ffi::SQLITE_CONFIG_MEMSTATUS, 0 as c_int);
            // Each page is a piece. Else a table for one statement takes room for twenty pages first.
            ffi::sqlite3_config(ffi::SQLITE_CONFIG_PAGECACHE, null_mut::<c_void>(), 0 as c_int, 0 as c_int);
        }
    });
}

/// The layout of a piece that holds `size` bytes after its header.
fn layout(size: usize) -> Option<Layout> {
    Layout::from_size_align(size.checked_add(HEADER)?, HEADER).ok()
}

/// What SQLite holds of the piece at `start`, once its size is written there.
///
/// # Safety
///
/// `start` is null or a piece with room for a header.
unsafe fn held(start: *mut u8, size: usize) -> *mut c_void {
    if start.is_null() {
        return null_mut();
    }
    // SAFETY: the caller's contract. A piece is aligned to its header.
    unsafe {
        start.cast::<usize>().write(size);

        start.add(HEADER).cast()
    }
}

/// Where the piece that SQLite holds as `held` starts, and the bytes it holds.
///
/// # Safety
///
/// `held` is a piece that [`held`] gave.
unsafe fn piece(held: *mut c_void) -> (*mut u8, usize) {
    // SAFETY: the caller's contract.
    unsafe {
        let start = held.cast::<u8>().sub(HEADER);

        (start, start.cast::<usize>().read())
    }
}

unsafe extern "C" fn take(size: c_int) -> *mut c_void {
    let size = usize::try_from(size).unwrap_or(0);
    let Some(layout) = layout(size) else { return null_mut() };

    // SAFETY: a layout has at least the bytes of its header.
    unsafe { held(alloc(layout), size) }
}

unsafe extern "C" fn free(given: *mut c_void) {
    if given.is_null() {
        return;
    }
    // SAFETY: SQLite gives back what `take` or `resize` gave it.
    unsafe {
        let (start, size) = piece(given);
        if let Some(layout) = layout(size) {
            dealloc(start, layout);
        }
    }
}

unsafe extern "C" fn resize(given: *mut c_void, size: c_int) -> *mut c_void {
    let size = usize::try_from(size).unwrap_or(0);
    // SAFETY: SQLite gives a piece it holds, whose layout is that of the size it was taken with.
    unsafe {
        let (start, old) = piece(given);
        let (Some(old), Some(new)) = (layout(old), layout(size)) else { return null_mut() };

        held(realloc(start, old, new.size()), size)
    }
}

unsafe extern "C" fn size_of(given: *mut c_void) -> c_int {
    // SAFETY: as for `free`.
    c_int::try_from(unsafe { piece(given) }.1).unwrap_or(c_int::MAX)
}

/// SQLite asks for what a size is rounded up to, which has to be a multiple of 8.
unsafe extern "C" fn rounded(size: c_int) -> c_int {
    size.saturating_add(7) & !7
}

unsafe extern "C" fn starts(_: *mut c_void) -> c_int {
    ffi::SQLITE_OK
}

unsafe extern "C" fn ends(_: *mut c_void) {}
