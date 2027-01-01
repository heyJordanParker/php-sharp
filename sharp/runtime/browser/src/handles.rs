//! The page's numbers of its objects, as `handles.c` of sharp/runtime keeps them for each thread.

use std::cell::UnsafeCell;
use std::mem::ManuallyDrop;

#[repr(C)]
pub struct Handles {
    count: u32,
    room: u32,
    back: *mut u32,
}

#[repr(transparent)]
pub struct List(UnsafeCell<Handles>);

// SAFETY: a page has one thread.
unsafe impl Sync for List {}

#[unsafe(export_name = "sharp_handles")]
static HANDLES: List = List(UnsafeCell::new(Handles { count: 0, room: 0, back: std::ptr::null_mut() }));

#[unsafe(no_mangle)]
pub extern "C" fn sharp_handles_here() -> *mut Handles {
    HANDLES.0.get()
}

/// Makes room in the list for one more number given back.
///
/// # Safety
///
/// `list` is the page's own, which no other code reads now.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_handles_grow_list(list: *mut Handles) {
    // SAFETY: the caller's contract above, and `back` is a `Vec` of `room` numbers this function made.
    unsafe {
        let mut numbers = if (*list).room == 0 {
            Vec::new()
        } else {
            Vec::from_raw_parts((*list).back, (*list).room as usize, (*list).room as usize)
        };
        let room = ((*list).room * 2).max(64);
        numbers.reserve_exact(room as usize - numbers.len());
        let mut numbers = ManuallyDrop::new(numbers);
        (*list).back = numbers.as_mut_ptr();
        (*list).room = room;
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_handles_grow() {
    // SAFETY: no other code reads the list while this runs.
    unsafe { sharp_handles_grow_list(HANDLES.0.get()) };
}
