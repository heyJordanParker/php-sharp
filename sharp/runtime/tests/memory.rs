use std::hint::black_box;
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

use sharp_runtime::memory::memory_get_peak_usage;
use sharp_runtime::memory::memory_get_usage;
use sharp_runtime::memory::memory_reset_peak_usage;

/// Set in the process that makes the copies.
const COPIES: &str = "SHARP_TEST_COPIES";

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
        churn();
        // SAFETY: the call ends the copy.
        unsafe { libc::_exit(0) };
    }
    let mut status = 0;
    // SAFETY: the copy is this process's child, and the status lives through the call.
    unsafe { libc::waitpid(copy, &raw mut status, 0) };

    libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0
}

/// A program that starts another one forks while its other threads run. The copies are made in a process that runs this
/// test alone, since one holds what the other tests have open until it runs.
#[test]
fn a_forked_copy_gets_memory_while_other_threads_ask_for_it() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::var_os(COPIES).is_some() {
        make_copies_while_threads_ask_for_memory();
        return Ok(());
    }
    let test = "memory::a_forked_copy_gets_memory_while_other_threads_ask_for_it";
    let ran = Command::new(std::env::current_exe()?).args(["--exact", test]).env(COPIES, "").output()?;
    let printed = String::from_utf8_lossy(&ran.stdout);

    if !ran.status.success() || !printed.contains("1 passed") {
        return Err(printed.into());
    }

    Ok(())
}

fn make_copies_while_threads_ask_for_memory() {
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
