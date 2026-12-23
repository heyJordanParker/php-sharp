# An app imports Rust crates and Go modules, and C and C++ libraries through their crates

## Problem

#th_waih5n3tcs6d. A PHP# app can't use a library written in C, Rust, C++ or Go. PHP's bridge takes 82 ns a call, and Rust's 1.15. So a big app can't be built on a fast Rust web framework. No app waits for it today. Keeping it costs work at each new Rust: its format changed 12 times in 2026.

Source, the language owner, who started the work on 12-22:

> The purpose of this is to be able to build a web server base on a great Rust MVC package (for exmaple), not to optimize CLI apps

> No boilerplate should be required.

> I want the minimum surface area so those 3rd party plugins can work, not lower level code that turns off our safety & native validation

## sharp

`sharp/mago`.

### Capabilities

```diff
+ - A PHP# developer can use a Rust crate or a Go module as a package.
+ - A PHP# developer can use a C or C++ library through the crate that carries it.
+ - A PHP# developer can see which parts of a package PHP# leaves out, and why.
```

### Precedent

```diff
+ - Packages in other languages: Swift's importer. The compiler reads a library's own declarations and shows
+   them as the language's types.
```

Deviations:

- **No C headers and no unsafe types.** Swift reads C headers too, and hands their pointers to the developer unchecked. PHP# reads only Rust and Go, whose types say who owns each value.
- **Its two readers** are `rustdoc` and Go's type checker, in place of Clang.

### API changes

Every package is a line in `[dependencies]`:

```toml
[dependencies]
axum = { crate = "^0.8" }
tokio = { crate = "^1", features = ["net"] }
goldmark = { go = "github.com/yuin/goldmark", version = "^1.8" }
rusqlite = { crate = "^0.44", features = ["bundled"] }   # SQLite, which is C
geo = { path = "packages/geo" }                          # a crate or a Go module of the app's own
```

`sharp add package` writes the line, with `--crate` or `--go`.

**A C or C++ library comes in its crate.** A C header doesn't say how long a text is, who frees a value, or whether the library keeps it. The crate says it in Rust's types, so PHP# checks an app's use of SQLite as it checks its own code. 85 of the 90 methods on `rusqlite`'s connection, statement and rows are safe, with no pointer.

```csharp
import Rusqlite.Connection;

const db = Connection.open("shop.db").unwrap();
const name = db.query_row("select name from customers where id = ?1", [id], row => row.get<string>(0));
```

**The app imports it by its key, and names stay as the package spells them,** but a namespace starts with a capital.

```csharp
import Axum.Axum;
import Axum.Router;
import Axum.Routing;
import Tokio.Net.TcpListener;

public async void main()
{
    const app = new Router().route("/", Routing.get(() => "Hello"));
    const listener = (await TcpListener.bind("0.0.0.0:8080")).unwrap();
    (await Axum.serve(listener, app)).unwrap();
}
```

`TcpListener` is `tokio`'s, so the app names it. Without it the error says "`TcpListener` comes from tokio. Run sharp add package --crate tokio".

**No syntax is added:**

| In the package | In PHP# |
| --- | --- |
| integer, float, bool | the same. One out of range throws `ArgumentOutOfRangeException` |
| text, bytes | `string`, `Bytes`. Go text that is no UTF-8 throws |
| `Vec`, slice, a map | `List`, `Map`, copied |
| `Option`, a pointer that may be null | `T?` |
| Rust `Result`, Go `(T, error)`, a tuple | `Result<T, E>`, a tuple |
| plain data struct, enum, constant | `struct`, enum, `const` |
| any other type | a class |
| trait, Go interface | an interface a PHP# class can implement |
| closure, function pointer | a function value |
| generic | a generic, filled with the types the app uses |
| `async fn`, or a result Rust can await | an `async` method |
| a `Serialize` or `Deserialize` bound | any value `Json` can write or read |

**What stays out,** as a compile error with its reason: an `unsafe` function, a raw pointer, a union, a macro the caller must invoke, and Go's `any`. So does a C or C++ library that has no crate. Someone writes that crate first.

**An imported item has `uses any`,** as in a plain PHP package.

### Depends on

sharp/runtime, and Rust, Go and Clang where a project needs them. Clang compiles the C inside a crate. `sharp restore` downloads them from conda-forge, in the versions this `sharp` was tested with, so the developer installs nothing. macOS's C headers are Zig's, 7.7 MB. With them and no Apple SDK, the crates of SQLite, zstd, libgit2, WebP and `aws-lc` compiled.

A crate that looks for a library on the machine stops the build with the library's name. Its `bundled` or `vendored` feature, where it has one, brings it.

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

`[dependencies]` and `sharp.lock` belong to `crates/packages`. Cargo and Go choose versions, `sharp.lock` keeps them, and `exclude-newer` and `[advisories]` check them.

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
3. **From first principles** it needs a package's declarations and each value's owner. Rust's types and Go's collector say both.
4. **Today's Architecture supports it** once #th_ika7yk3twbiz links native code.

```text
package ─▶ rustdoc │ go/types ─▶ importer ─▶ declarations ─▶ checker
                                               └▶ glue ─▶ its own compiler ─▶ linker
```

```diff
+ sharp/mago/crates/importer/   the mapping, two readers and their glue
  sharp/mago/crates/packages/   the new keys, and each lock inside sharp.lock
```

**Glue** is built again when a version or a used generic changes. All crates are one Cargo project, and all Go modules one archive.

**Safety:**

- **A borrowed value keeps its owner alive.** Changing the owner meanwhile throws `InvalidOperationException`.
- **A value lent to a callback,** as `row` is above, throws once the callback has returned.
- **A method that takes `self` empties the object.** A later use is a compile error, or throws through another holder.
- **What Rust needs `Send` for follows `parallel()`'s rules,** but may be `async` and have effects. Rust says which types may not leave their thread, and capturing one is a compile error.
- **A handler can hold one object for all requests.** Where Rust lets only one thread at a time use it, as a `rusqlite` connection, the glue locks it, and calls take turns. A value borrowed from it, such as a statement, keeps the turn until it ends, and holding one across an `await` is a compile error, as in Rust.

**A slow call holds its thread, as in Rust.** An app gives it to `tokio`'s `Task.spawn_blocking`, or uses an async crate, such as `tokio-postgres`, which holds none.

**Async.** Rust futures run on one tokio runtime in the glue. A Rust framework polls a PHP# handler on its own threads, and PHP#'s I/O wakes it there.

**Failures.** A panic becomes a PHP# exception and, in a callback, the reverse. A Go panic on the package's own goroutine ends the program with exit 101. A bug in a crate's C can break memory, as in a Rust program.

**The app stays one file.** Programs with SQLite, zstd, libgit2 and HarfBuzz ran as one static file on Linux. There, `sharp`'s start code passes a Go archive the program's arguments, or it crashes.

**Rejected:**

- **C headers read directly,** which revisions 1 to 5 tried. It takes unchecked pointers, notes written for each library, or checks at run time, which miss a library's own pool. Even a text in a SQLite row needs one of them.
- **C in a sandbox:** slower.

**Tasks,** each complete, after #th_wiuvoywillt3: Rust, then Go.

## Verification

| System | Check | Expected |
| --- | --- | --- |
| Mapping | import `reqwest`, `axum`, `rusqlite`, `tokio-postgres` and `goldmark` | each item is imported, or named with its reason |
| C and C++ in crates | an app with SQLite, zstd, libgit2 and HarfBuzz, on macOS and Linux | right answers, from one file |
| A lent row | keep `row`, and use it after `query_row` | `InvalidOperationException` |
| Rust | `reqwest` posts a PHP# object as JSON, then sends that request twice | the server gets its fields, then a compile error |
| Threads | an `axum` handler changes a captured list | `parallel-shared-write` |
| One server | an `axum` handler uses one `rusqlite` connection and one `goldmark` renderer made at start, across an `await`, 64 clients | right answers, and ThreadSanitizer silent |
| Memory | 1,000,000 objects of each language | flat, AddressSanitizer silent |
| Slow calls | 64 queries of 200 ms in `spawn_blocking`, on 4 threads | a page with no query still answers in under 10 ms |
| Failures | a handler throws | the next request answers 200 |
| Load | instructions a request takes: a text page, 8 KB of JSON, a SQLite row | at most 1,000 more than from a Rust handler |

**The server is as fast as Rust's.** A handler outside Rust took 770 instructions more for the text page (14,385 in Rust), 320 more for the row (28,720), and fewer for the JSON. A second run was within 25.

## Done when

Before the push to `master`, on the `sharp` its CI run built, with no Rust, Go or C compiler installed:

1. A new app with the `axum` program above builds and answers "Hello".
2. Each check above gives its expected result, with no wrapper, declaration or notes in the app.
3. A save that changes no use of a package is as fast as without it.

## Revisions

- 1 to 5: C and C++ headers were read directly.
- 6: C and C++ libraries come through their crates.
