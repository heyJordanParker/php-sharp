# How the runtime shares a value across threads

The detail of [design.md](design.md)'s A2 and A3, for the builder who changes `value.rs` and `statics.rs`.

## Counts

`holders` becomes an `AtomicI64`: a relaxed increment, and a release decrement with an acquire fence before the free, as `swift_release` does. The uniqueness test before an in-place change, `holders() > 1` in `own` (`value.rs` lines 332 and 763), loads with `Acquire`, as Swift's `isUniquelyReferenced` does, so a holder sees every read the last other holder made before it let go. Compiled code that changes or tests a count inline does the same. Retain and release leave a value that is never freed, counted from `1 << 62`, after one relaxed load, as the `parallel()` copy does. `cycles.rs`'s `add_holders` and `var.rs`'s unshared test use the same atomics, and each `Rc` a static reaches becomes an `Arc`.

## Statics

Every static runs its initial value on first use, as `docs/spec.md` line 925 says, so a class nobody uses runs nothing at start. The ready value lives in a `OnceLock` (read with no lock for a get-only static or `static lazy`, or holding an `RwLock` slot for a static with storage). User initialization runs outside `OnceLock`'s blocking initializer: the first call chain claims the empty slot in the generation's wait graph, computes the value, publishes it once into `OnceLock`, and wakes waiting chains. On a throw, unwind propagates the exception, clears slot ownership, and wakes waiters so the next reader retries and never sees a partial value. Reading a static your own chain is still initializing is a cycle and throws `DeadlockError`.

For a static with storage, reads on all threads share the `RwLock` read lock, so `EntityModel.built` and `DbContext.models`, read on every request, never queue. A write, a compound assignment, `++` and an element write through it take the write lock for read, change and write, after the right side is computed, which PHP computes first. The lock covers only the slot's read or swap and a built-in value's or collection's change. It is never held across user code: a `via` behavior, a callback, or anything that can call back into the static or pause its request runs outside it.

## Synchronized ownership and the wait graph

Each generation owns one wait graph shared by static first-use initialization (A3) and `synchronized` objects (A5). A `synchronized` object is owned by a call chain, not an OS thread, preserving `docs/spec.md` section 34 and `sharp_async.c` lines 710 to 745 across workers: an awaited nested call in the same chain re-enters and increments depth, each `Async.parallel` branch gets its own chain, and an independent caller suspends and queues until outermost exit even on the same worker thread. Recording ownership and checking a proposed wait run atomically against the wait graph, including awaited dependencies; any cycle (self-read, two-initializer, or mixed static and `synchronized`) throws `DeadlockError` naming the participants at the call that would close it. Unwind always releases ownership and wakes waiters.
