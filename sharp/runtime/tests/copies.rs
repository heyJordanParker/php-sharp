#![cfg(all(target_os = "linux", not(target_env = "musl"), any(target_arch = "x86_64", target_arch = "aarch64")))]

use std::ffi::c_void;

unsafe extern "C" {
    fn sharp_memcpy(to: *mut c_void, from: *const c_void, length: usize) -> *mut c_void;
    fn sharp_memmove(to: *mut c_void, from: *const c_void, length: usize) -> *mut c_void;
    fn sharp_memset(to: *mut c_void, value: i32, length: usize) -> *mut c_void;
    fn sharp_memcmp(a: *const c_void, b: *const c_void, length: usize) -> i32;
}

const LENGTHS: [usize; 21] =
    [0, 1, 3, 8, 16, 63, 64, 65, 200, 511, 512, 513, 640, 1000, 2047, 2048, 2049, 4096, 8192, 0x0001_0000, 5_000_000];

fn pattern(length: usize) -> Vec<u8> {
    (0..length).map(|at| (at % 251) as u8).collect()
}

#[test]
fn copies_and_fills_write_their_bytes_and_no_other() {
    for length in LENGTHS {
        for offset in [0, 1, 7] {
            let from = pattern(length + offset);
            let mut to = vec![0xAAu8; length + offset + 64];
            let mut expected = to.clone();
            expected[offset..offset + length].copy_from_slice(&from[offset..]);
            let target = to[offset..].as_mut_ptr().cast::<c_void>();
            // SAFETY: both buffers hold `length` bytes from `offset` on, and they are separate.
            let answered = unsafe { sharp_memcpy(target, from[offset..].as_ptr().cast(), length) };
            assert_eq!(answered, target);
            assert!(to == expected, "memcpy of {length} bytes at {offset}");

            expected[offset..offset + length].fill(0x5C);
            let target = to[offset..].as_mut_ptr().cast::<c_void>();
            // SAFETY: `to` holds `length` bytes from `offset` on.
            let answered = unsafe { sharp_memset(target, 0x5C, length) };
            assert_eq!(answered, target);
            assert!(to == expected, "memset of {length} bytes at {offset}");
        }
    }
}

#[test]
fn a_move_between_overlapping_bytes_keeps_what_was_there() {
    for length in LENGTHS {
        for distance in [1, 7, 8, 64, 300, 2048] {
            for (from, to) in [(0, distance), (distance, 0)] {
                let mut bytes = pattern(length + distance);
                let mut expected = bytes.clone();
                expected.copy_within(from..from + length, to);
                let start = bytes.as_mut_ptr();
                // SAFETY: `bytes` holds `length` bytes from `from` and from `to` on.
                unsafe { sharp_memmove(start.wrapping_add(to).cast(), start.wrapping_add(from).cast(), length) };
                assert!(bytes == expected, "memmove of {length} bytes from {from} to {to}");
            }
        }
    }
}

#[test]
fn a_comparison_answers_the_first_differing_byte() {
    for length in LENGTHS {
        let a = pattern(length);
        let mut b = a.clone();
        // SAFETY: each buffer holds `length` bytes.
        let compare = |a: &[u8], b: &[u8]| unsafe { sharp_memcmp(a.as_ptr().cast(), b.as_ptr().cast(), length) };
        assert_eq!(compare(&a, &b), 0, "equal {length} bytes");
        for at in [0, length / 2, length.saturating_sub(1)] {
            if at >= length {
                continue;
            }
            b[at] = 255;
            assert!(compare(&a, &b) < 0, "less at {at} of {length}");
            assert!(compare(&b, &a) > 0, "more at {at} of {length}");
            b[at] = a[at];
        }
    }
}
