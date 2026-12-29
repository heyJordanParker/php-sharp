# How the runtime shares a value across threads

The detail of [design.md](design.md)'s A2 and A3, for the builder who changes `value.rs` and `statics.rs`.

## Counts

`holders` becomes an `AtomicI64`: a relaxed increment, and a release decrement with an acquire fence before the free, as `swift_release` does. The uniqueness test before an in-place change, `holders() > 1` in `own` (`value.rs` lines 332 and 763), loads with `Acquire`, as Swift's `isUniquelyReferenced` does, so a holder sees every read the last other holder made before it let go. Compiled code that changes or tests a count inline does the same. Retain and release leave a value that is never freed, counted from `1 << 62`, after one relaxed load, as the `parallel()` copy does. `cycles.rs`'s `add_holders` and `var.rs`'s unshared test use the same atomics, and each `Rc` a static reaches becomes an `Arc`.

## Statics

Every static runs its initial value on first use, as `docs/spec.md` line 925 says, so a class nobody uses runs nothing at start. A get-only static and `static lazy` are a `OnceLock` of the value, read with no lock. A static with storage is a `OnceLock` of an `RwLock` slot: reads on all threads share the read lock, so `EntityModel.built` and `DbContext.models`, read on every request, never queue. A write, a compound assignment, `++` and an element write through it take the write lock for read, change and write, after the right side is computed, which PHP computes first. The lock covers only the slot's read or swap and a built-in value's or collection's change. It is never held across user code: a `via` behavior, a callback, or anything that can call back into the static or pause its request runs outside it.
