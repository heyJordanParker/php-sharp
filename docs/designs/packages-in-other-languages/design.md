# An app imports packages written in Rust, Go, C and C++

## Problem

#th_waih5n3tcs6d. A PHP# app can't use a library written in C, Rust, C++ or Go. PHP's bridge takes 82 ns a call, and Rust's 1.15. So a big app can't be built on a fast Rust web framework. No app waits for it today, and each new Rust costs work: its format changed 12 times in 2026.

Source, the language owner, who started the work on 12-22:

> The purpose of this is to be able to build a web server base on a great Rust MVC package (for exmaple), not to optimize CLI apps

> what the shit, no fucking wrappers should be required OBVIOUSLY

> I want the minimum surface area so those 3rd party plugins can work, not lower level code that turns off our safety & native validation

## sharp

`sharp/mago`.

### Capabilities

```diff
+ - A PHP# developer can use a Rust crate or a Go module as a package.
+ - A PHP# developer can use a C or C++ library, through its crate or straight from its header.
+ - A PHP# developer can see which parts of a package PHP# leaves out, and why.
```

### Precedent

```diff
+ - Packages in other languages: Swift's importer. The compiler reads a library's own declarations and shows
+   them as the language's types.
```

Deviations:

- **No pointer type.** Swift lets a developer read through a C pointer. In PHP# an app can only pass it on.
- **Two readers more:** `rustdoc` and Go's type checker, beside Swift's own, Clang.

### API changes

```toml
[dependencies]
axum = { crate = "^0.8" }
tokio = { crate = "^1", features = ["net"] }
goldmark = { go = "github.com/yuin/goldmark", version = "^1.8" }
rusqlite = { crate = "^0.44", features = ["bundled"] }   # SQLite, which is C
pricer = { path = "packages/pricer", header = "pricer.h" }  # C or C++ with no crate
```

`sharp add package` writes the line, with `--crate`, `--go` or `--header`.

**A C or C++ library is best used through its crate.** A header doesn't say how long a text is, who frees a value, or whether the library keeps it. The crate says so in Rust's types, so PHP# checks an app's use of SQLite as it checks its own code. I counted the crates of 60 well-known C and C++ libraries: 52 have mostly safe functions.

**One with no crate comes from its header, and nobody writes a wrapper.** As in a Swift package's C target, its folder's C and C++ files are compiled, or its `.a` file is linked. 280 of SQLite's 291 functions map, and all 168 of libpq's. PHP# checks each type, not what the library does with it. As in Swift and C#, a wrong length or a closed handle can break the program's memory. The build names each such package.

```csharp
import Rusqlite.Connection;

const db = Connection.open("shop.db").unwrap();
using orders = db.prepare("select total from orders where customer = ?1").unwrap();
const name = db.query_row("select name from customers where id = ?1", [id], row => row.get<string>(0));
```

**The app imports it by its key, and names stay as the package spells them,** but a namespace starts with a capital.

```csharp
import Axum.Axum;
import Axum.Router;
import Axum.Routing;
import Tokio.Net.TcpListener;

const app = new Router().route("/", Routing.get(() => "Hello"));
const listener = (await TcpListener.bind("0.0.0.0:8080")).unwrap();
(await Axum.serve(listener, app)).unwrap();
```

Without `tokio` in the file, the error names the command that adds it.

**No syntax is added:**

| In the package | In PHP# |
| --- | --- |
| integer, float, bool | the same. One out of range throws `ArgumentOutOfRangeException` |
| text, bytes | `string`, `Bytes`. Go text that is no UTF-8 throws |
| `Vec`, slice, a map | `List`, `Map`, copied |
| fixed array | a list literal of that length, as `[id]` above |
| `Option`, a pointer that may be null | `T?` |
| Rust `Result`, Go `(T, error)`, a tuple | `Result<T, E>`, a tuple |
| plain data struct, enum, constant | `struct`, enum, `const` |
| any other type | a class |
| trait, Go interface | an interface a PHP# class can implement |
| closure, function pointer | a function value. A plain one fits where Rust wants an `async` one |
| C text, `const char *` | `string`, up to its first zero byte |
| C data going in, `const void *` | `Bytes`, lent for the call |
| C pointer coming out | a class with no members. C fills a `T **` parameter, so the call returns it |
| generic | a generic, filled with the types the app uses |
| `async fn`, or a result Rust can await | an `async` method |
| a `Serialize` or `Deserialize` bound | any value `Json` can write or read |

**An imported item has `uses any`.** What stays out, as a compile error with its reason: an `unsafe` function, a raw pointer in Rust, a union, a macro the caller must invoke, a C function with `...`, and Go's `any`.

### Depends on

sharp/runtime, and Rust, Go and Clang where a project needs them. `sharp restore` downloads them from conda-forge, in the versions this `sharp` was tested with. macOS's C headers are Zig's. The crates of SQLite, zstd, libgit2 and WebP compiled with them and no Apple SDK.

## sharp-runtime

`sharp/runtime`.

### Capabilities

none

### Precedent

Swift's runtime, unchanged.

### API changes

New: an object that holds a foreign value and its owner, and a task any thread can poll.

### Depends on

unchanged

## Overlaps

`crates/packages` owns `[dependencies]` and `sharp.lock`. Cargo and Go choose the versions it keeps.

## UX changes

```diff
  ## Install the packages
+ Sees: the first time, "Downloaded Rust 1.100.1 for axum.", and the same for Go and Clang.
  ## Build a project
+ Sees: "axum: 264 of 294 items imported. `sharp list package axum` names the rest."
```

## Architecture

1. **One Precedent:** Swift's importer.
2. **Each Module's Precedent still holds.**
3. **From first principles** it needs a package's declarations and each value's owner. Rust's types and Go's collector say both. A C header says only the first.
4. **Today's Architecture supports it** once #th_ika7yk3twbiz links native code.

```text
package ─▶ rustdoc │ go/types │ Clang ─▶ importer ─▶ declarations ─▶ checker
                                               └▶ glue ─▶ its own compiler ─▶ linker
```

```diff
+ sharp/mago/crates/importer/   the mapping, three readers and their glue
  sharp/mago/crates/packages/   the new keys, and each lock inside sharp.lock
```

**Glue** is built again when a version or a used generic changes.

**Safety:**

- **A borrowed value keeps its owner alive.** Changing the owner meanwhile throws `InvalidOperationException`.
- **A value lent to a callback,** as `row` is above, throws once the callback has returned.
- **A method that takes `self` empties the object.** A later use is a compile error, or throws through another holder.
- **What Rust needs `Send` for follows `parallel()`'s rules,** but may be `async` and have effects.
- **A handler can hold one object for all requests.** Where Rust lets one thread at a time use it, as a `rusqlite` connection, calls take turns. The handler that has the turn can call it again, as in a loop over rows that writes.
- **A value that borrows and has something to release, as a statement, is `Disposable`.** So it needs `using`, and its turn ends with its block. Holding one across an `await` is a compile error, as in Rust.

**A slow call holds its thread, as in Rust.** An app gives it to `tokio`'s `Task.spawn_blocking`, or uses an async crate.

**Async.** Rust futures run on one tokio runtime in the glue. A Rust framework polls a PHP# handler on its own threads.

**Failures.** A panic becomes a PHP# exception and, in a callback, the reverse. A Go panic on its own goroutine ends the program.

**The app stays one file.** Programs with SQLite, zstd, libgit2 and HarfBuzz ran as one static file on Linux.

**Rejected:**

- **C only through crates,** as revision 6. A library with no crate then needs a wrapper first.
- **Checking C at run time,** as revision 5. It misses a library's pool.

**Tasks,** each complete, after #th_wiuvoywillt3: Rust, Go, then headers.

## Verification

| System | Check | Expected |
| --- | --- | --- |
| Mapping | import `reqwest`, `tokio-postgres` and `goldmark` | each item is imported, or named with its reason |
| Both programs above | build them as written | they run |
| A header alone | open a C library, pass a text, read one, close it | right answers, with only its line written |
| C in crates | an app with SQLite, zstd and libgit2, on macOS and Linux | right answers, from one file |
| A lent row | use `row` after `query_row` | `InvalidOperationException` |
| Rust | `reqwest` sends one request twice | a compile error |
| One connection | a handler writes to it in a loop over its rows, then ends | every row is written, and the next request gets its turn |
| One server | a handler uses one `rusqlite` connection and one `goldmark` renderer, 64 clients | right answers, and ThreadSanitizer silent |
| Memory | 1,000,000 objects of each language | flat |
| Slow calls | 64 queries of 200 ms in `spawn_blocking`, 4 threads | a page with no query answers in under 10 ms |
| Load | instructions of a request to a handler that returns a constant text | at most 1,000 more than from a Rust handler |

**What is measured is the crossing, not PHP#'s own code.** A stand-in handler, written in Rust behind a C boundary, took 770 instructions more than Rust's 14,385. PHP#'s code comes on top, and its speed is #th_ika7yk3twbiz's to prove. The Rust task also counts a page of JSON and one with a SQLite row, beside Rust's.

## Done when

Before the push to `master`, on the `sharp` its CI run built, with no Rust, Go or C compiler installed:

1. A new app with the `axum` program above builds and answers "Hello".
2. Each check above gives its expected result, with no wrapper or notes in the app.
3. A save that changes no use of a package is as fast as without it.

## Revisions

- 1 to 5: C and C++ from headers, checked at run time.
- 6: only through crates.
- 7: a header where there is no crate.
