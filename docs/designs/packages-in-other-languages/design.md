# An app imports packages written in C, C++, Rust and Go

## Problem

#th_waih5n3tcs6d. A PHP# app can't use a library written in C, Rust, C++ or Go. PHP's bridge takes 82 ns a call, and Rust's 1.15. No app waits for it today, and each new Rust costs work: its format changed 12 times in 2026.

Source, the language owner, who started the work on 12-22:

> The purpose of this is to be able to build a web server base on a great Rust MVC package (for exmaple), not to optimize CLI apps

> what the shit, no fucking wrappers should be required OBVIOUSLY

> We're giving them the capability not doing everything FOR them. This needs to work, not stop all mistakes.

> we want it to work & cover the main cases (reliable, fast & established libraries that can save devs many hours)

## sharp

`sharp/mago`.

### Capabilities

```diff
+ - A PHP# developer can use a C or C++ library, a Rust crate or a Go module as a package.
+ - A PHP# developer can see which parts of a package PHP# leaves out, and why.
```

### Precedent

```diff
+ - Packages in other languages: Swift's importer. The compiler reads a library's own declarations and shows
+   them as the language's types.
```

Deviations:

- **Three readers:** Clang, as Swift's, `rustdoc` and Go's type checker.
- **A C function with `...` is imported.** Swift leaves it out, and `curl_easy_setopt` is one. The glue is C, so it passes the arguments the app wrote.
- **A C++ exception is thrown in PHP#.** Swift doesn't pass one on.

### API changes

```toml
[dependencies]
axum = { crate = "^0.8" }
tokio = { crate = "^1", features = ["net"] }
goldmark = { go = "github.com/yuin/goldmark", version = "^1.8" }
libpq = { conda = "^19" }           # C and C++, from conda-forge
pricer = { path = "packages/pricer" }  # the app's own C, C++, Rust or Go
```

`sharp add package` writes the line, with `--conda`, `--crate` or `--go`. conda-forge is pixi's registry. It brings what a library needs, as OpenSSL for `libpq`.

**A C library is used as its own manual says:**

```csharp
import Libpq.Libpq;

const shop = Libpq.PQconnectdb("dbname=shop");
const rows = Libpq.PQexec(shop, "select name from customers");
for (let row = 0; row < Libpq.PQntuples(rows); row++) {
    names.add(Libpq.PQgetvalue(rows, row, 0).text());
}
Libpq.PQclear(rows);
Libpq.PQfinish(shop);
```

**A C pointer is a `Pointer<T>`,** a new class in `Sharp.Interop`. PHP# checks no length and frees nothing, so a mistake can crash the app, as in C.

| Member | What it does |
| --- | --- |
| `Pointer.allocate<T>(count)`, `free()` | memory for C to fill, and its release |
| `pointer[i]` | reads or writes the value at `i` |
| `text()`, `text(length)`, `bytes(length)` | copies out a text up to its zero byte, or that many bytes |
| `to<U>()`, `isNull` | reads it as another type, and tells a null |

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

**No syntax is added:**

| In the package | In PHP# |
| --- | --- |
| integer, float, bool | the same. One out of range throws `ArgumentOutOfRangeException` |
| text, bytes | `string`, `Bytes`. Go text that is no UTF-8 throws |
| `Vec`, slice, a map | `List`, `Map`, copied |
| fixed array | a list literal of that length |
| `Option`, a pointer that may be null | `T?` |
| Rust `Result`, Go `(T, error)`, a tuple | `Result<T, E>`, a tuple |
| plain data struct, enum, constant | `struct`, enum, `const` |
| any other type | a class |
| C's sized numbers | `int` or `float`. Behind a pointer `CInt`, `CChar` and so on, as in Swift |
| a C pointer | `Pointer<T>` |
| a `const` pointer C reads | also takes a `string`, `Bytes`, a `List` or `null` |
| a C union | a class with every member, sharing one memory |
| C++ class, `std::string`, `std::vector`, `std::map` | a class with its methods, `string`, `List`, `Map` |
| trait, Go interface | an interface a PHP# class can implement |
| closure, function pointer | a function value. A plain one fits where Rust wants an `async` one. One given to C lives while the app holds it, as in C# |
| generic, C++ template | a generic, filled with the types the app uses |
| `async fn`, or a result Rust can await | an `async` method |
| a `Serialize` or `Deserialize` bound | any value `Json` can write or read |

**An imported item has `uses any`.** What stays out, as a compile error with its reason: a Rust `unsafe` function or raw pointer, a macro that takes arguments, and Go's `any`. A macro that is a number or a text is a `const`.

### Depends on

sharp/runtime, and Rust, Go and Clang where a project needs them. `sharp restore` downloads them from conda-forge, in the versions this `sharp` was tested with. macOS's C headers are Zig's.

## sharp-runtime

`sharp/runtime`.

### Capabilities

none

### Precedent

Swift's runtime, unchanged.

### API changes

New: `Pointer`, an object that holds a Rust or Go value and its owner, and a task any thread can poll. A function value given to C goes through libffi.

### Depends on

unchanged

## Overlaps

`crates/packages` owns `[dependencies]` and `sharp.lock`. conda-forge's solver, Cargo and Go choose the versions it keeps.

## UX changes

```diff
  ## Install the packages
+ Sees: the first time, "Downloaded Rust 1.100.1 for axum.", and the same for Go and Clang.
+ Sees: "Installed libpq 19.0 and 4 packages it needs."
  ## Build a project
+ Sees: "axum: 264 of 294 items imported. `sharp list package axum` names the rest."
  ## Publish a project
+ Sees: an app with a conda-forge library gets a `lib/` folder beside its file, and on Linux needs glibc.
```

## Architecture

1. **One Precedent:** Swift's importer.
2. **Each Module's Precedent still holds.**
3. **From first principles** it needs a package's declarations and each value's owner. Rust's types and Go's collector say both. In C the developer is the owner.
4. **Today's Architecture supports it** once #th_ika7yk3twbiz links native code.

```text
package ─▶ Clang │ rustdoc │ go/types ─▶ importer ─▶ declarations ─▶ checker
                                               └▶ glue ─▶ its own compiler ─▶ linker
```

```diff
+ sharp/mago/crates/importer/   the mapping, three readers and their glue
  sharp/mago/crates/packages/   the new keys, and each lock inside sharp.lock
```

**Rust and Go values:**

- **A borrowed value keeps its owner alive.** Changing the owner meanwhile throws `InvalidOperationException`.
- **A value lent to a callback** throws once the callback has returned.
- **A method that takes `self` empties the object.** A later use is a compile error, or throws through another holder.
- **What Rust needs `Send` for follows `parallel()`'s rules.**
- **A handler can hold one object for all requests.** Where Rust lets one thread at a time use it, as a `rusqlite` connection, calls take turns. The one that has the turn can call it again.
- **A value that borrows and has something to release, as a statement, is `Disposable`.** So it needs `using`, and its turn ends with its block. Holding one across an `await` is a compile error, as in Rust.

**C and C++ get none of this.** The library's manual says which thread may use an object, and when it ends.

**A slow call holds its thread, as in Rust.** An app gives it to `tokio`'s `Task.spawn_blocking`, or uses an async crate.

**Async.** Rust futures run on one tokio runtime. A Rust framework polls a handler on its own threads.

**Failures.** A Rust panic becomes a PHP# exception and, in a callback, the reverse. A Go panic on its own goroutine ends the program.

**One file.** Crates, Go modules and C or C++ sources are linked into the app. A conda-forge library is a shared one, so it stays beside it.

**Rejected:**

- **C only through Rust crates,** as revision 8. That is a wrapper.
- **Checking C at run time,** as revision 5. It is a memory engine, and still misses mistakes.

**Tasks,** each complete: C and C++ once #th_ika7yk3twbiz compiles classes, Rust after #th_wiuvoywillt3, then Go.

## Verification

| System | Check | Expected |
| --- | --- | --- |
| Mapping | import SQLite, libpq, zlib, zstd, libcurl, RE2, `reqwest` and `goldmark` | each item is imported, or named with its reason |
| SQLite | write and read a text, a blob, an int and a null | the same values |
| libpq | the program above, on a real Postgres | every name |
| zlib, zstd | pack 1 MB and unpack it | the same bytes |
| libcurl | fetch a page with `curl_easy_setopt` and a callback that keeps the body | the page |
| RE2 | match with groups, and a C++ function that throws | the groups, then the exception |
| The app's own C | a folder with `pricer.h` and `pricer.c` | its answer |
| A lent value | keep `rusqlite`'s row after its callback | `InvalidOperationException` |
| Rust | `reqwest` sends one request twice | a compile error |
| One connection | a handler writes to it in a loop over its rows, then ends | every row is written, and the next request gets its turn |
| One server | a handler uses one `rusqlite` connection and one `goldmark` renderer, 64 clients | right answers, and ThreadSanitizer silent |
| Memory | 1,000,000 Rust and Go objects | flat |
| Load | instructions of a request to a handler that returns a constant text | at most 1,000 more than from a Rust handler. A stand-in took 770 |

## Done when

Before the push to `master`, on the `sharp` its CI run built, with no Rust, Go or C compiler installed:

1. A new app with the `axum` program above builds and answers "Hello".
2. Each check above gives its expected result, with no wrapper in the app.
3. A save that changes no use of a package is as fast as without it.

## Revisions

- 1 to 5: C and C++ from headers, checked at run time.
- 6 to 8: C through crates.
- 9: C and C++ from headers, with plain pointers.
