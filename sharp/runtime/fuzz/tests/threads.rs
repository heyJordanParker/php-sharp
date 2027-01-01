//! A fault of threads that end. The test fails until it is fixed.

use std::time::Duration;

use sharp_runtime::memory::memory_get_usage;
use sharp_runtime::parallel;

/// A thread that ends hands on its free pieces, and neither what it has not cut of its runs nor a piece that is the
/// only one of its size.
#[test]
fn a_thread_that_ends_leaves_no_memory_behind() {
    let rounds = |count: usize| {
        for _ in 0..count {
            // SAFETY: each call holds only values of its own.
            unsafe {
                parallel::each(16, 4, Duration::ZERO, &|index| {
                    drop((0..40).map(|at| vec![index as u8; 20 + at * 90]).collect::<Vec<_>>());
                });
            }
        }

        memory_get_usage()
    };
    rounds(100);
    let before = rounds(300);
    let after = rounds(300);
    assert!(after < before + 1_000_000, "300 runs of 4 threads leave {} bytes", after - before);
}
