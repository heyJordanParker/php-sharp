use std::hint::black_box;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

use sharp_runtime::memory::memory_get_peak_usage;
use sharp_runtime::memory::memory_get_usage;
use sharp_runtime::memory::memory_reset_peak_usage;

#[test]
fn memory_is_what_the_allocator_holds() {
    let kept = vec![1u8; 1 << 24];
    assert!(memory_get_usage() > 0);
    let used = memory_get_usage();
    assert!(memory_get_peak_usage() >= used);
    memory_reset_peak_usage();
    assert!(memory_get_peak_usage() > 0);
    drop(kept);
}

/// Asks for memory of the sizes the heap keeps in lists every thread reaches.
fn churn() {
    for size in [100 * 1024, 600 * 1024, 4 * 1024 * 1024, 48 * 1024 * 1024] {
        black_box(Vec::<u8>::with_capacity(size));
    }
}

/// Forks, and answers whether the copy, which has this thread alone, got the memory it asked for.
fn a_copy_gets_memory() -> bool {
    // SAFETY: the copy asks for memory and ends.
    let copy = unsafe { libc::fork() };
    if copy == 0 {
        // A copy that waits for a thread it does not have ends by this alarm.
        // SAFETY: the call takes a number of seconds.
        unsafe { libc::alarm(5) };
        // The copy holds what the other tests have open, and a port one of them closes has to stop answering.
        for descriptor in 3..1024 {
            // SAFETY: the call takes a number, and nothing of the copy holds it.
            unsafe { libc::close(descriptor) };
        }
        churn();
        // SAFETY: the call ends the copy.
        unsafe { libc::_exit(0) };
    }
    let mut status = 0;
    // SAFETY: the copy is this process's child, and the status lives through the call.
    unsafe { libc::waitpid(copy, &raw mut status, 0) };

    libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0
}

/// A program that starts another one forks while its other threads run.
#[test]
fn a_forked_copy_gets_memory_while_other_threads_ask_for_it() {
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while !done.load(Ordering::Relaxed) {
                    churn();
                }
            });
        }
        let stuck = (0..300).find(|_| !a_copy_gets_memory());
        done.store(true, Ordering::Relaxed);

        assert_eq!(stuck, None, "a copy waited for a lock of the heap's that no thread of its holds");
    });
}
