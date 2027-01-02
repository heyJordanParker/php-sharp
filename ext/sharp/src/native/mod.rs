#![allow(non_camel_case_types, non_snake_case)]

mod process;
mod text;

use std::ptr;
use std::slice;

#[repr(C)]
pub struct sharp_native_str {
    ptr: *const u8,
    len: usize,
}

impl sharp_native_str {
    pub(crate) unsafe fn bytes<'a>(&self) -> &'a [u8] {
        unsafe { slice::from_raw_parts(self.ptr, self.len) }
    }
}

impl From<String> for sharp_native_str {
    fn from(string: String) -> Self {
        string.into_bytes().into()
    }
}

impl From<Vec<u8>> for sharp_native_str {
    fn from(bytes: Vec<u8>) -> Self {
        let bytes = Box::into_raw(bytes.into_boxed_slice());
        Self {
            ptr: bytes.cast::<u8>(),
            len: bytes.len(),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_native_str_free(string: sharp_native_str) {
    drop(unsafe {
        Box::from_raw(ptr::slice_from_raw_parts_mut(
            string.ptr.cast_mut(),
            string.len,
        ))
    });
}
