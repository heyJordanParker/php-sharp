//! When what the components of a page keep was worked out, and when what they read changed. The compiler calls these where
//! a program reads and writes, as its `remember.rs` says.

use std::sync::atomic::AtomicI64;
use std::sync::atomic::Ordering::Relaxed;

/// How many things a change is told of apart. More share one, which then works out more than it has to.
const SLOTS: usize = 64;

/// The time, which counts changes.
static NOW: AtomicI64 = AtomicI64::new(1);

/// When each thing changed last.
static CHANGED: [AtomicI64; SLOTS] = [const { AtomicI64::new(0) }; SLOTS];

#[unsafe(no_mangle)]
pub extern "C" fn sharp_remember_change(slot: i64) -> i64 {
    let now = sharp_remember_now() + 1;
    NOW.store(now, Relaxed);
    if let Some(changed) = usize::try_from(slot).ok().and_then(|slot| CHANGED.get(slot)) {
        changed.store(now, Relaxed);
    }

    now
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_remember_now() -> i64 {
    NOW.load(Relaxed)
}

/// Whether what was worked out then still stands, where `read` has a bit for each thing it reads.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_remember_stands(then: i64, read: i64) -> bool {
    then != 0
        && CHANGED.iter().enumerate().all(|(slot, changed)| (read >> slot) & 1 == 0 || changed.load(Relaxed) <= then)
}

/// Whether both are one object, or null. Nothing reads the objects.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_remember_same(one: *const u8, other: *const u8) -> bool {
    one == other
}
