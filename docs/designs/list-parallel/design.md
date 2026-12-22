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

That resize is PHP# code over a list of pixels. The same prototype on work a library does:

| Median | `map` | Threads, one item at a time |
| --- | --- | --- |
| 200 thumbnails of a 1200x800 JPEG with `Imagick`, Linux, 8 CPUs | 4.7 s | 1.5 s |
| One element from each of 1,000 HTML pages with `Dom.HTMLDocument`, Linux, 8 CPUs | 2.56 s | 0.61 s |
| The same pages, macOS, 20 cores | 1.89 s | 0.44 s |

The Linux images ship `Imagick` and `gd`. The macOS release has neither. Each lambda takes an item's bytes, creates the `Imagick` or the document itself, and returns a string.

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

`uses none` alone doesn't say everything the check asks, so the documentation of both methods states the rest: the function changes nothing it shares, and is a lambda or a method named in the call. A helper that takes a function and passes it on to `parallel().map` is refused, with the error `parallel-unknown-call`.

Four new errors, `parallel-shared-write`, `parallel-effect`, `parallel-unknown-call` and `parallel-not-copied`, under `UX changes`.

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
- **#th_ika7yk3twbiz:** its runtime runs `parallel()` over one shared heap. It keeps this API and the checker's work, and drops the engine section and `parallel-not-copied` with the engine.

## UX changes

none to `sharp/mago/UX.md`. `sharp build` prints four new errors in the form it prints every error:

```text
error[parallel-shared-write]: the lambda parallel().map runs writes image.width,
  and image comes from the list, which every core shares.
  Return a new value instead.
error[parallel-effect]: the lambda parallel().map runs uses Files, an effect.
  Run I/O with Async.parallel.
error[parallel-unknown-call]: the lambda parallel().map runs calls Imagick.thumbnailImage,
  which is plain PHP, on image.picture, which every core shares.
  PHP# can't see whether the call changes it. Create the Imagick inside the lambda.
error[parallel-unknown-call]: parallel().map runs transform, a function value
  PHP# can't see into. Write the lambda in the call to parallel().map.
error[parallel-not-copied]: the lambda parallel().map runs returns Dom.HTMLDocument,
  which can't move from one core to another.
  Read what you need from it inside the lambda, and return that.
```

```text
error[parallel-not-copied]: the lambda parallel().map runs reads this.opened, a DateTimeImmutable,
  which can't move from one core to another.
  Read it into a variable of another type before the call.
```

Jordan approved the first two. The other two are new limits, and he sees them before `parallel()` is released: `images.parallel().map(image => image.resize(200, 200))` doesn't compile for an `Image` that holds an `Imagick`. It compiles for one that holds its bytes. An `async` lambda gets the second one, saying that it is `async`.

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
- **A type that can't be copied,** as Rust refuses a type that isn't `Send`: the list's items, the function's result or a captured variable it names has a type that is, or holds in a field, one of PHP's own objects, such as a `Dom` document, a `DateTimeImmutable`, a `WeakMap` or a generator. `BcMath\Number` is copied. PHP#'s own `DateTime`, `Decimal` and collections are too.
- **A read of such a field of `this`,** in the lambda or in any body it calls. The solve already holds every body the lambda reaches. A lambda that uses `this.width` captures all of `this`, so a field nothing reads isn't refused.

So `images.parallel().map(image => image.resize(200, 200))` compiles when `Image` holds its pixels or bytes. When `Image` holds an `Imagick`, it is `parallel-unknown-call`: ImageMagick's object changes in place, and every core shares it. A lambda that creates the `Imagick` from an item's bytes and returns bytes compiles.

`TimeZone` keeps each zone's rules in a static, `rulesByName`. The check doesn't count that write, since each thread keeps its own rules and they are the same everywhere. Without this, no lambda could read a zoned `DateTime`.

Reading `this`, a captured object or a static is allowed. An object the lambda creates may be changed freely.

### The run

1. The caller runs items itself for 1 ms. A short list ends here, and no thread starts.
2. It then asks the pool for threads, and goes on until one is ready. The pool starts on its first use and is kept. A thread opens an interpreter with the app's classes for this list, and closes it at the end.
3. The caller waits. Each thread takes the next item, copies it, runs the function and hands back the result. The caller is blocked, so its objects don't change while threads read them.
4. The caller copies each result into its place, then runs the items no thread could.

### What makes the result the same as `map`'s

- **Copies know their originals.** A result that is, or holds, a copy of a caller's object gets the caller's own object there. `filter` sends back only yes or no, and the caller builds the list from its own items.
- **Enum cases** cross by class and case name, so `===` holds. A `Map` and a `Set` are rebuilt, with keys that are objects or cases hashed again.
- **Statics:** a thread copies the caller's value on first use. For a static the caller hasn't used yet, the thread asks the caller, which is waiting. The caller runs the initial value once, while no thread is copying from it, and the thread copies the value and goes on with its item.
- **`lazy` properties:** a value a thread computes on a copy is stored in the caller's object too, unless one is there already, which then replaces it in the result.
- **Memory they share:** a string or a table that came from the caller goes back as the caller's own, so the results take what they take under `map`.
- **Effect objects:** a lambda that reads `this.width` captures all of `this`, its `Database` included. An object of an effect class crosses as a placeholder. The check already proves the lambda never uses it, and it returns as the original.

### When the caller runs an item itself

This is safe because the function has no effects and changes nothing.

- **A value turns out not to copy.** The build refuses every type that names one. It can't see one behind `Any`, an interface, an `Iterable` or a subclass. At the first one, the threads take no more items, and the caller runs that item and the rest, as `map` does. The work done twice is at most one item for each thread, and not the whole list.
- **It threw.** No thread takes a later item. The caller runs the first item in the list that threw, and its exception has its own trace.
- **Memory ran out,** as `Limits` says.

A field of `this` that can't be copied crosses as a placeholder, as an effect object does. The check proves that no body the lambda reaches reads it.

### Limits

- **Memory:** the caller and the threads take from one count, the caller's limit, as they need it. No thread is given a share. When the count is full, the threads stop, their memory is freed, and the caller runs the items that are left, alone. So a program that fits its limit with `map` fits it with `parallel()`, and one that doesn't gets `map`'s error. ImageMagick's own memory is outside this limit, as it is under `map`. With `parallel()`, each thread holds one picture's at a time.
- **Time:** when the caller's time limit passes, or it is stopped, each thread stops at its next instruction check, and the caller ends as it does today.

### Rejected

- **Waiting for the native build.** The developer gets the same call sooner, and the checker's part is kept.
- **No error for a type that can't be copied,** revision 1's choice. The developer wrote `parallel()` for speed, would get none, and would not be told.
- **Following a function value through a helper to each of its callers.** The error names the line to change, and no program has needed it.
- **PHP's `parallel` extension.** It loses enum identity, refuses a `Map`, and turns a file handle into an int.

The check and the engine are pushed first. `parallel()` joins the library in the same release, so no release has the call without its speed.

## Verification

- **The check,** in `crates/analyzer/tests/sharp.rs`, one test each: a write to an item, to an object the item holds, to `this`, to a static, `count += 1`, `seen.add(x)`, a write two calls deep, a write in one override, a helper's function parameter, a plain PHP method on an item, an effect, an `async` lambda, a `DateTimeImmutable` field of `this` read in the lambda and read two calls deep, and a `Dom.HTMLDocument` as the item, as the result, in a field of the result and captured. Each is refused with the error of its kind. Reading `this.width` in a class that holds a `Database` and a `DateTimeImmutable`, changing an object the lambda made, parsing a `Dom.HTMLDocument` inside the lambda, and reading a zoned `DateTime`, compile.
- **The same result,** in the engine's tests: each program runs with `map` and with `parallel().map`, and both outputs are compared. It covers returned items under `===`, enum cases, a `Map` with enum keys, a `Set`, statics used and unused before, a `lazy` object, a captured `Database`, a generator behind `Any`, and two items that throw.
- **The threads run:** the comparison tests use a list that takes over 1 ms, and assert that more than one thread ran items, except where the values can't be copied.
- **Limits:** under a 128 MB limit, each of 100 items builds a 40 MB string and returns its length. `map` holds one string at a time and passes. Eight threads would need 320 MB, so the count fills on every run. The test asserts that the threads stopped, that the caller ran items after that, and that the result is `map`'s. A list that passes the limit under `map` fails with the same error under `parallel()`. A time limit stops a list whose items never end.
- **Work done twice:** a list whose results are generators behind `Any` runs each item at most twice, and at most one item for each thread twice. A static first used by a late item doesn't send its item back.
- **The web server:** two requests call `parallel()` at once, and each gets its own result.

## Done when

On the published release, in a new console project, median of 5:

1. 1,000 image resizes with `parallel().map` take at most 0.9 s on Linux with 8 CPUs and on macOS with 20 cores, where `map` takes 2.27 s and 3.75 s.
2. Their peak memory is at most 10% above `map`'s.
3. A list of 10 small ints takes no longer than with `map`, within 1 ms.
4. `images.parallel().map(image => image)` gives the same objects under `===`, and `filter` too.
5. A lambda that writes to an item, one that reads a file, one that calls a plain PHP method on an item and one that returns a `Dom.HTMLDocument` each stop `sharp build` with the error above.
6. Reading one element from each of 1,000 HTML pages with `Dom.HTMLDocument` takes at most 0.75 s on Linux with 8 CPUs and 0.55 s on macOS with 20 cores, where `map` takes 2.56 s and 1.89 s.
7. 200 thumbnails of a 1200x800 JPEG, with an `Imagick` created in the lambda, take at most 1.8 s on Linux with 8 CPUs, where `map` takes 4.7 s.
8. Under a 128 MB limit, 100 items that each build a 40 MB string and return its length finish with `parallel().map`, with `map`'s result.

## Revisions

1. First version.
2. After Jarvis's review: a type that can't be copied and a call the check can't see into each get an error. A value found at run time not to copy stops the threads. A static is made on the caller while the thread waits. The threads and the caller share one memory count. The bars gain work done by a library.
3. `Imagick` is in the Linux images, which revision 2 denied. It is measured, and has a bar.
4. After Jarvis's second review: reading a field of `this` that can't be copied is an error. The memory check fills the count on every run. The two new errors are named as limits that Jordan sees.
