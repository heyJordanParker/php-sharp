# list.parallel() runs a list's work on every core

The thread is #th_fgeahro6fen6.

## Problem

A PHP# developer's own code runs on one core. Resizing 1,000 images takes as long on a machine with 20 cores as on one core, and a developer who needs the speed leaves PHP# for that part.

`Async.parallel` doesn't help. It runs calls at once while they wait for I/O, on one thread.

Source, Jordan: "how do we get the SPEED?" on 12-19, "if this is JUST this one paralell command & the rest is internals, that's approved" on 12-19, and "get htis f*cking parallel() going" on 12-22.

It was to wait for the native build. The engine lane's prototype (#th_fgeahro6fen6-3egnpj) shows that today's engine can do it:

| 1,000 image resizes, median | `map` | Threads, one item at a time |
| --- | --- | --- |
| Linux, 8 CPUs | 2.27 s, 791 MB | 0.83 s, 819 MB |
| macOS, 20 cores | 3.75 s, 811 MB | 0.80 s, 839 MB |

## sharp

`sharp/mago`, with the standard library and `docs/spec.md`.

### Capabilities

```diff
  ## Run and test
+ - A PHP# developer can run a list's map or filter on every core.
```

Every other line is unchanged.

### Precedent

```diff
+ - Work on every core: Rust's rayon. `par_iter().map(f).collect()` takes a function that shares nothing it changes.
```

PHP#'s `async` copies tokio, Rust's half for I/O. rayon is Rust's half for CPU work. The engine section lists the deviations.

### API changes

`docs/spec.md`, section 12, and `ListMembers.sharp`:

```diff
+ public ParallelList<T> parallel()
+
+ public final class ParallelList<T>
+ {
+     public List<TResult> map<TResult>(Function<TResult(T) uses none> transform);
+     public List<T> filter(Function<bool(T) uses none> predicate);
+ }
```

The result is the one `map` or `filter` on the list gives: the same values, in the list's order, and the same objects under `===`. When the function throws, the caller gets the exception of the first item that throws, as `map` gives it.

Two new errors, `parallel-shared-write` and `parallel-effect`, under `UX changes`.

### Depends on

unchanged.

## engine

`ext/sharp`, inside `php-http`. It has no Module files, and this design writes none, because #th_ika7yk3twbiz removes the engine.

### Capabilities

none of its own.

### Precedent

rayon: one pool for the process, one thread for each core, and each thread takes its next item when it is free. The prototype's batches of one item are what keep memory near `map`'s.

Four deviations, all because each engine thread has its own objects, where Rust's threads share one heap:

- **Values are copied** to a thread and back.
- **An item a thread can't run, the caller runs.**
- **The caller starts the list itself,** since opening an interpreter costs up to 2 ms and rayon's threads cost microseconds.
- **`parallel()` inside `parallel()` runs in order** on the thread it is on.

### API changes

`Sharp\Internal\parallelMap` and `Sharp\Internal\parallelFilter`, which only the standard library calls.

### Depends on

unchanged. It doesn't use PHP's `parallel` extension.

## Overlaps

- **`Async.parallel` and `list.parallel()`:** `Async.parallel` owns waiting for I/O, and `list.parallel()` owns CPU work. The error `parallel-effect` sends one to the other.
- **#th_ika7yk3twbiz:** its runtime runs `parallel()` over one shared heap. It keeps this API, both errors and the checker's work, and drops the engine section with the engine.

## UX changes

none to `sharp/mago/UX.md`. `sharp build` prints two new errors in the form it prints every error:

```text
error[parallel-shared-write]: the lambda parallel().map runs writes image.width,
  and image comes from the list, which every core shares.
  Return a new value instead.
error[parallel-effect]: the lambda parallel().map runs uses Files, an effect.
  Run I/O with Async.parallel.
```

Jordan approved both. An `async` lambda gets the second one, saying that it is `async`.

## Architecture

1. **One Precedent?** Yes, rayon. The deviations have one cause, engine threads that share no objects.
2. **Does it still hold?** Yes. The checker refuses what Rust's `Fn` and `Sync` refuse. The native build removes the deviations.
3. **From first principles:** the function may change nothing that existed before it ran, and may have no effect. Then the order of the items can't matter, and running an item twice gives the same result. Everything below rests on that.
4. **Does today's Architecture support that?** Yes for the check: the solved effects already hold what each body changes, through every call and every override. It misses captured variables, so that is added. `php-http` already runs one interpreter for each worker thread.

### The check

It reads the solve that laws use, for the function given to `parallel()`. It refuses:

- **An effect,** through any call.
- **A change to an item, a captured variable, an object either one reaches, or a static.** The solve records changes to `this`, a parameter and shared state today. It gets one more root, a captured variable, so `count += 1` and `seen.add(x)` are found.
- **A call it can't see into that could make such a change:** a function value whose lambda isn't known there, and a plain PHP method called on, or given, an object the lambda didn't create. An `extern` line states effects and not changes.

Reading `this`, a captured object or a static is allowed. An object the lambda creates may be changed freely.

### The run

1. The caller runs items itself for 1 ms. A short list ends here, and no thread starts.
2. It then asks the pool for threads, and goes on until one is ready. The pool starts on its first use and is kept. A thread opens an interpreter with the app's classes for this list, and closes it at the end.
3. The caller waits. Each thread takes the next item, copies it, runs the function and hands back the result. The caller is blocked, so its objects don't change while threads read them.
4. The caller copies each result into its place, then runs the items the threads gave back.

### What makes the result the same as `map`'s

- **Copies know their originals.** A result that is, or holds, a copy of a caller's object gets the caller's own object there. `filter` sends back only yes or no, and the caller builds the list from its own items.
- **Enum cases** cross by class and case name, so `===` holds. A `Map` and a `Set` are rebuilt, with keys that are objects or cases hashed again.
- **Statics:** a thread copies the caller's value on first use. A static the caller hasn't used yet has its initial value run once, on the caller, so the item goes back to it.
- **`lazy` properties:** a value a thread computes on a copy is stored in the caller's object too, unless one is there already, which then replaces it in the result.
- **Effect objects:** a lambda that reads `this.width` captures all of `this`, its `Database` included. An object of an effect class crosses as a placeholder. The check already proves the lambda never uses it, and it returns as the original.

### When a thread gives an item back

The caller runs the item itself, which is safe because the function has no effects and changes nothing:

- its value or its result can't be copied, such as a generator, a `DateTimeImmutable` or a `WeakMap`
- it needs a static the caller hasn't used yet
- it threw. The caller then throws the real exception, with its own trace, for the first such item in the list
- it ran out of the thread's memory

If a captured value can't be copied, every item stays with the caller. That program is right and no faster. No error tells the developer, and the spec says which values do this.

### Limits

- **Memory:** the threads share what is left of the caller's memory limit, in equal parts, so a program never takes more than its limit.
- **Time:** when the caller's time limit passes, or it is stopped, each thread stops at its next instruction check, and the caller ends as it does today.

### Rejected

- **Waiting for the native build.** The developer gets the same call sooner, and the checker's part is kept.
- **An error for a value that can't be copied.** `map` accepts it, so a program would fail only because it asked for speed.
- **PHP's `parallel` extension.** It loses enum identity, refuses a `Map`, and turns a file handle into an int.

The check and the engine are pushed first. `parallel()` joins the library in the same release, so no release has the call without its speed.

## Verification

- **The check,** in `crates/analyzer/tests/sharp.rs`, one test each: a write to an item, to an object the item holds, to `this`, to a static, `count += 1`, `seen.add(x)`, a write two calls deep, a write in one override, an unknown function value, a plain PHP method on an item, an effect, and an `async` lambda. Each is refused. Reading `this.width` in a class that holds a `Database`, and changing an object the lambda made, compile.
- **The same result,** in the engine's tests: each program runs with `map` and with `parallel().map`, and both outputs are compared. It covers returned items under `===`, enum cases, a `Map` with enum keys, a `Set`, statics used and unused before, a `lazy` object, a captured `Database`, a generator, and two items that throw.
- **The threads run:** the comparison tests use a list that takes over 1 ms, and assert that more than one thread ran items, except where the values can't be copied.
- **Limits:** a list that passes the memory limit under `map` fails with the same error under `parallel()`. A time limit stops a list whose items never end.
- **The web server:** two requests call `parallel()` at once, and each gets its own result.

## Done when

On the published release, in a new console project, median of 5:

1. 1,000 image resizes with `parallel().map` take at most 0.9 s on Linux with 8 CPUs and on macOS with 20 cores, where `map` takes 2.27 s and 3.75 s.
2. Their peak memory is at most 10% above `map`'s.
3. A list of 10 small ints takes no longer than with `map`, within 1 ms.
4. `images.parallel().map(image => image)` gives the same objects under `===`, and `filter` too.
5. A lambda that writes to an item and a lambda that reads a file each stop `sharp build` with the error above.

## Revisions

1. First version.
