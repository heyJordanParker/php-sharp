# An app imports packages written in C, C++, Rust and Go

## Problem

#th_waih5n3tcs6d. A PHP# app can't use a library written in C, Rust, C++ or Go. PHP's bridge takes 82 ns a call, and Rust's 1.15. So a big app can't be built on a fast Rust web framework. No app waits for it today. Keeping it costs work at each new Rust, Go or Clang: the file that defines Rust's format changed 12 times in 2026.

Source, the language owner, who started the work on 12-22:

> The purpose of this is to be able to build a web server base on a great Rust MVC package (for exmaple), not to optimize CLI apps

> No boilerplate should be required.

> I want the minimum surface area so those 3rd party plugins can work, not lower level code that turns off our safety & native validation

## sharp

`sharp/mago`.

### Capabilities

```diff
+ - A PHP# developer can use a Rust crate, a Go module, or a C or C++ library as a package.
+ - A PHP# developer can see which parts of a package PHP# leaves out, and why.
```

### Precedent

```diff
+ - Packages in other languages: Swift's importer. The compiler reads a library's own declarations and shows
+   them as the language's types.
```

Deviations:

- **No unsafe types.** Swift hands an unclear C pointer to the developer. PHP# checks it while the program runs, as Boehm's collector does.
- **Rust and Go** get the same importer, fed by `rustdoc` and Go's type checker.

### API changes

Every package is a line in `[dependencies]`:

```toml
[dependencies]
axum = { crate = "^0.8" }
tokio = { crate = "^1", features = ["net"] }
goldmark = { go = "github.com/yuin/goldmark", version = "^1.8" }
libpq = { conda = "^19" }                  # C and C++, from conda-forge
geo = { path = "packages/geo" }            # C or C++ sources, a crate or a Go module
```

`sharp add package` writes the line, with `--crate`, `--go` or `--conda`.

**C and C++ come from conda-forge,** the registry pixi reads, built for macOS and Linux. `libpq` brings OpenSSL, and `re2` brings abseil, so the app names one package. Both ran on 12-23.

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

`TcpListener` is `tokio`'s, so the app names `tokio`, as a Rust app does. Without it the error says "`TcpListener` comes from tokio. Run sharp add package --crate tokio".

**No syntax is added:**

| In the package | In PHP# |
| --- | --- |
| integer, float, bool | the same. One out of range throws `ArgumentOutOfRangeException` |
| text, bytes | `string`, `Bytes`. C and Go text that is no UTF-8 throws |
| `Vec`, slice, `std::vector`, a map | `List`, `Map`, copied |
| `Option`, a pointer that may be null | `T?` |
| Rust `Result`, Go `(T, error)`, a tuple | `Result<T, E>`, a tuple |
| plain data struct, enum, constant | `struct`, enum, `const` |
| any other type | a class |
| trait, Go interface, C++ abstract class | an interface a PHP# class can implement |
| closure, function pointer | a function value |
| generic, template | a generic, filled with the types the app uses |
| `async fn`, or a result Rust can await | an `async` method |
| a `Serialize` or `Deserialize` bound | any value `Json` can write or read |

**What stays out,** as a compile error with its reason: a union, a C variadic function, a macro the caller must invoke, and Go's `any`.

**A C header doesn't say what a pointer is,** so the loosest meaning is taken and checked:

| In a C header | In PHP# |
| --- | --- |
| `const char *` | `string` |
| `const` pointer to a number or a pointer | `List` |
| the same with no `const` | a value given, or left out, and handed back beside the result |
| pointer to a struct | a class, which the library's own function closes |
| a struct's pointer to several values | a `List` as long as its memory block |
| `void *` | `null`, `Bytes` or a C object |

`Sqlite3.open(":memory:")` returns `(int, Sqlite3?)`.

**An imported item has `uses any`,** as in a plain PHP package.

### Depends on

sharp/runtime, `rattler`, which is pixi's library for conda-forge, and Clang, Rust or Go where a project needs it. `sharp restore` downloads them from conda-forge, in the versions this `sharp` was tested with, so the developer installs nothing. macOS's C headers are Zig's, 7.7 MB. With no Apple SDK, Clang compiled SQLite, `ring`, `aws-lc` and a Go archive with them.

## sharp-runtime

`sharp/runtime`.

### Capabilities

none

### Precedent

Swift's runtime, unchanged.

### API changes

New: an object that holds a foreign value and its owner, C's memory, and a task any thread can poll.

### Depends on

unchanged

## Overlaps

`[dependencies]` and `sharp.lock` belong to `crates/packages`. Cargo, Go and `rattler` choose versions, `sharp.lock` keeps them, and `exclude-newer` and `[advisories]` check them.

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
3. **From first principles** it needs a package's declarations, from its compiler, and each value's owner, from Rust's types and C's memory.
4. **Today's Architecture supports it** once #th_ika7yk3twbiz links native code.

```text
package ─▶ rustdoc │ Clang │ go/types ─▶ importer ─▶ declarations ─▶ checker
                                               └▶ glue ─▶ its own compiler ─▶ linker
```

```diff
+ sharp/mago/crates/importer/   the mapping, three readers and their glue
  sharp/mago/crates/packages/   the new keys, and each lock inside sharp.lock
```

**Glue** is built again when a version or a used generic changes. All crates are one Cargo project, and all Go modules one archive.

**Safety:**

- **A borrowed value keeps its owner alive.** Changing the owner meanwhile throws `InvalidOperationException`.
- **A method that takes `self` empties the object.** A later use is a compile error, or throws through another holder.
- **What Rust needs `Send` for follows `parallel()`'s rules,** but may be `async` and have effects.
- **A handler can hold C, C++ and Go objects.** They move between threads, and calls on one, and on those it made, take turns. A turn and the check below took 4 ns.

**Safety in C.** The program supplies the memory C asks for, so it knows which blocks live and how long each is:

- A call on a closed object throws `InvalidOperationException`.
- A text lent to C ends at a page nothing can touch, so a wrong length ends the program with exit 101 and names the call.
- C may keep a text. Its place is used again once a scan, while no C call runs, finds no pointer to it. A text C gives away is copied, and freed the same way. In a test, 300,000 kept texts stayed right in 6 MB, at most 45 ns each.

**This can't catch** a bug in the library, a race on its own globals, or an object closed inside a pool the library runs. SQLite has such a pool, and `sharp` turns it off.

**Async.** Rust futures run on one tokio runtime in the glue. A Rust framework polls a PHP# handler on its own threads, and PHP#'s I/O wakes it there.

**Failures.** A panic or a C++ exception becomes a PHP# exception, and the other way in a callback. C can't carry one, so there it ends the program with exit 101, as a Go panic on the package's own goroutine does.

**Linux.** An app with a conda-forge library links glibc in place of musl, and its libraries go in `lib/` beside its file. On musl, `sharp`'s start code passes a Go archive the program's arguments, without which it crashes.

**Rejected:** notes for a C library, which are boilerplate. C in a sandbox, which slows it.

**Tasks,** each complete, after #th_u5zk27mnsqzl: C with conda-forge, Rust after #th_wiuvoywillt3, Go, then C++.

## Verification

| System | Check | Expected |
| --- | --- | --- |
| Mapping | import `reqwest`, `axum`, `goldmark`, RE2, SQLite and libpq | each item is imported, or named with its reason |
| C | open, use and close SQLite, libpq, zlib and hiredis, then use each | results, then the exception |
| C's memory | a length past a text, then 1,000,000 kept texts | exit 101, then flat memory and right rows |
| Rust | `reqwest` posts a PHP# object as JSON, then sends that request twice | the server gets its fields, then a compile error |
| Threads | an `axum` handler changes a captured list | `parallel-shared-write` |
| One server | an `axum` handler uses one SQLite connection, RE2 pattern and `goldmark` renderer made at start, across an `await`, 64 clients | right answers, and ThreadSanitizer silent |
| Memory | 1,000,000 objects of each language | flat, AddressSanitizer silent |
| Failures | a handler throws | the next request answers 200 |
| Load | a text page, 8 KB of JSON and a SQLite row, 64 clients | requests, CPU and p99 at most 10% behind Rust |

**The server is as fast as Rust's.** The load test of 12-23, in the thread, served 275,257 text pages a second from a Rust handler and 276,796 from one outside Rust, with CPU 3% higher. One handler's runs differed by up to 20%, so the bar is 10%.

## Done when

Before the push to `master`, on the `sharp` its CI run built, with no Rust, Go or C compiler installed:

1. A new app with the `axum` program above builds and answers "Hello".
2. Each check above gives its expected result, with no wrapper, declaration or notes in the app.
3. A save that changes no use of a package is as fast as without it.

## Revisions

- 1, 2: C libraries needed written notes.
- 3: C needs nothing written and comes from conda-forge, in place of `lib` and `system`. Objects move between threads. The load test is in.
