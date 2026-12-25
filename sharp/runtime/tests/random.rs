//! A process that forks draws other numbers than its parent does.

use sharp_runtime::random::random_bytes;
use sharp_runtime::random::random_int;

/// What `draw` gives in a child of a fork and then in the parent.
fn drawn_apart(draw: impl Fn() -> [u8; 8]) -> ([u8; 8], [u8; 8]) {
    let mut ends = [0; 2];
    // SAFETY: `ends` holds the two descriptors the call writes.
    let piped = unsafe { libc::pipe(ends.as_mut_ptr()) };
    assert_eq!(piped, 0, "the system made no pipe");
    let [read, write] = ends;
    // SAFETY: the child only draws, writes what it drew and exits.
    let child = unsafe { libc::fork() };
    assert!(child >= 0, "the system made no process");
    if child == 0 {
        let drawn = draw();
        // SAFETY: the call reads `drawn`, for its length.
        unsafe { libc::write(write, drawn.as_ptr().cast(), drawn.len()) };
        // SAFETY: the child ends without running the parent's cleanups.
        unsafe { libc::_exit(0) };
    }
    // SAFETY: the parent has no use for the end its child writes to.
    unsafe { libc::close(write) };
    let mut from_child = [0; 8];
    // SAFETY: the call writes `from_child`, for its length.
    let received = unsafe { libc::read(read, from_child.as_mut_ptr().cast(), from_child.len()) };
    assert_eq!(received, 8, "the child wrote what it drew");
    // SAFETY: the pipe is read.
    unsafe { libc::close(read) };
    // SAFETY: the child is one we made, and no status is asked for.
    unsafe { libc::waitpid(child, std::ptr::null_mut(), 0) };

    (from_child, draw())
}

#[test]
fn a_forked_process_draws_other_ints_than_its_parent() {
    let byte = |_| u8::try_from(random_int(0, 255).unwrap_or_default()).unwrap_or_default();
    let draw = || std::array::from_fn(byte);
    // The parent's generator holds numbers it has not given yet, which a child would give too.
    let _ = draw();

    let (child, parent) = drawn_apart(draw);

    assert_ne!(child, parent, "the child and its parent drew the same");
}

#[test]
fn a_forked_process_draws_other_bytes_than_its_parent() {
    let draw = || random_bytes(8).ok().and_then(|bytes| bytes.try_into().ok()).unwrap_or_default();

    let (child, parent) = drawn_apart(draw);

    assert_ne!(child, parent, "the child and its parent drew the same");
}
