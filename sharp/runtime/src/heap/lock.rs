//! The lock of the heap's lists, which takes no memory.
//!
//! `std::sync::Mutex` is a pthread's on macOS, which boxes itself as it is first locked, so the heap that locks one to
//! give a piece asks the heap for a piece to lock it.

use std::cell::UnsafeCell;
use std::ops::Deref;
use std::ops::DerefMut;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

/// What a thread holds while it reads or writes the value, which no other thread does until it lets go.
pub(super) struct Lock<T> {
    held: AtomicBool,
    value: UnsafeCell<T>,
}

// SAFETY: only the thread that holds the lock reaches the value.
unsafe impl<T: Send> Sync for Lock<T> {}

impl<T> Lock<T> {
    pub(super) const fn new(value: T) -> Self {
        Self { held: AtomicBool::new(false), value: UnsafeCell::new(value) }
    }

    pub(super) fn lock(&self) -> Held<'_, T> {
        let mut spun = 0u32;
        while self.held.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
            // What the holder does is a few steps, so it is let go of soon, and a holder the system paused is given
            // the processor.
            if spun < 64 {
                std::hint::spin_loop();
                spun += 1;
            } else {
                std::thread::yield_now();
            }
        }

        Held(self)
    }

    /// Takes the lock until [`release`](Self::release), as a fork does.
    pub(super) fn hold(&self) {
        std::mem::forget(self.lock());
    }

    /// Lets go of a lock that [`hold`](Self::hold) took.
    pub(super) fn release(&self) {
        self.held.store(false, Ordering::Release);
    }
}

pub(super) struct Held<'lock, T>(&'lock Lock<T>);

impl<T> Deref for Held<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        // SAFETY: this thread holds the lock.
        unsafe { &*self.0.value.get() }
    }
}

impl<T> DerefMut for Held<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: this thread holds the lock.
        unsafe { &mut *self.0.value.get() }
    }
}

impl<T> Drop for Held<'_, T> {
    fn drop(&mut self) {
        self.0.held.store(false, Ordering::Release);
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "a test stops on an answer it does not get")]
mod tests {
    use super::Lock;

    #[test]
    fn threads_that_lock_it_change_the_value_one_at_a_time() {
        static COUNT: Lock<u64> = Lock::new(0);
        let threads: Vec<_> = std::iter::repeat_with(|| {
            std::thread::spawn(|| {
                for _ in 0..10_000 {
                    let mut count = COUNT.lock();
                    // A thread that got in between the read and the write would lose a step.
                    let read = *count;
                    std::thread::yield_now();
                    *count = read + 1;
                }
            })
        })
        .take(8)
        .collect();
        for thread in threads {
            thread.join().unwrap();
        }

        assert_eq!(*COUNT.lock(), 80_000);
    }
}
