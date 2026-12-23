# An app imports packages written in C, C++, Rust and Go

## Problem

#th_waih5n3tcs6d. A PHP# app can't use a library written in C, Rust, C++ or Go. PHP's bridge takes 82 ns a call, and Rust's 1.15. No app waits for it today.

Source, the language owner:

> what the shit, no fucking wrappers should be required OBVIOUSLY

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
- **A C function with `...` is imported.** Swift leaves it out, and `curl_easy_setopt` is one.
- **A C++ exception is thrown in PHP#.**
- **`headers` names the library's header,** as its manual's `#include` does. Swift reads it from a module map, a file someone writes for each library.
- **A C++ name keeps its overloads.** PHP#'s own classes still have one method per name. Swift has overloads too.

### API changes

```toml
[dependencies]
axum = { crate = "^0.8" }
tokio = { crate = "^1", features = ["net"] }
goldmark = { go = "github.com/yuin/goldmark", version = "^1.8" }
libpq = { conda = "^19", headers = ["libpq-fe.h"] }           # C and C++, from conda-forge
pricer = { path = "packages/pricer", headers = ["pricer.h"] }  # the app's own C, C++, Rust or Go
```

`sharp add package` writes the line, with `--conda` and `--headers`, `--crate` or `--go`. conda-forge, pixi's registry, brings what a library needs, as OpenSSL for `libpq`.

**`import Libpq.Libpq` holds what `headers` declare,** and what they include from the same package: 188 functions for `libpq-fe.h`. The package's other headers stay out. A C or C++ line without `headers` is a compile error that lists them. The app links the shared libraries of the package and of those it needs.

**A C library is used as its own manual says:**

```csharp
import Libpq.Libpq;

const shop = Libpq.PQconnectdb("dbname=shop");
const rows = Libpq.PQexec(shop, "select name from customers");
names.add(Libpq.PQgetvalue(rows, 0, 0).text());
Libpq.PQclear(rows);
```

**A C pointer is a `Pointer<T>`,** a new class in `Sharp.Interop`. PHP# checks and frees nothing, so a mistake can crash the app, as in C.

| Member | What it does |
| --- | --- |
| `Pointer.allocate<T>(count)`, `free()` | memory for C to fill, and its release |
| `pointer[i]` | reads or writes the value at `i` |
| `text()`, `text(length)`, `bytes(length)` | copies out a text up to its zero byte, or that many bytes |
| `to<U>()`, `isNull` | reads it as another type, and tells a null |

**A text given to C stays in place until its block ends,** as a compound literal does in C. A library that keeps it longer is told to copy it, as its manual says:

```csharp
Libsqlite.sqlite3_bind_text(insert, 1, name, -1, Libsqlite.SQLITE_TRANSIENT);
```

**The arguments pick a C++ overload,** as in C++. Forms that take the same PHP# types are one, and the app gets the one that carries a length, or the widest number. So RE2's four constructors are two: `new RE2(pattern)` and `new RE2(pattern, options)`.

**The app imports it by its key, and names stay as the package spells them,** but a namespace starts with a capital.

```csharp
import Axum.Router;   // and Axum.Axum, Axum.Routing, Tokio.Net.TcpListener

const app = new Router().route("/", Routing.get(() => "Hello"));
const listener = (await TcpListener.bind("0.0.0.0:8080")).unwrap();
(await Axum.serve(listener, app)).unwrap();
```

**No syntax is added:**

| In the package | In PHP# |
| --- | --- |
| integer, float, bool | the same. One out of range throws `ArgumentOutOfRangeException` |
| text, bytes | `string`, `Bytes`. Go text that is no UTF-8 throws |
| `Vec`, slice, a map | `List`, `Map`, copied. A fixed array takes a list literal of its length |
| `Option`, a pointer that may be null | `T?` |
| Rust `Result`, Go `(T, error)`, a tuple | `Result<T, E>`, a tuple |
| plain data struct, enum, constant | `struct`, enum, `const` |
| any other type | a class |
| C's sized numbers | `int` or `float`. Behind a pointer `CInt`, `CChar` and so on, as in Swift |
| a C pointer | `Pointer<T>` |
| a `const` pointer C reads | also takes a `string`, `Bytes`, a `List` or `null` |
| a C union | a class with every member, sharing one memory |
| C++ class, `std::vector`, `std::map` | a class with its methods, `List`, `Map` |
| `std::string`, `std::string_view` | `string`. Behind a pointer `StdString` and `StringView`, which `text()` reads |
| trait, Go interface | an interface a PHP# class can implement |
| closure, function pointer | a function value. A plain one fits where Rust wants an `async` one. One given to C lives while the app holds it, as in C# |
| generic, C++ template | a generic, filled with the types the app uses |
| `async fn`, or a result Rust can await | an `async` method |
| a `Serialize` or `Deserialize` bound | any value `Json` can write or read |

**An imported item has `uses any`.** What stays out, as a compile error with its reason: a Rust `unsafe` function or raw pointer, a macro that takes arguments, and Go's `any`. Any other macro with a value is a `const` of the type Clang gives it: 520 of the 522 in `sqlite3.h`, `SQLITE_TRANSIENT` among them.

### Depends on

sharp/runtime, and Rust, Go and Clang where a project needs them. `sharp restore` downloads them from conda-forge. macOS's C headers are Zig's.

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

`crates/packages` owns `[dependencies]` and `sharp.lock`. Each ecosystem's own solver picks the versions.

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
3. **From first principles** it needs a package's declarations and each value's owner. In C the developer is the owner.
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
- **A handler can hold one object for all requests.** Where Rust lets one thread at a time use it, as a `rusqlite` connection, calls take turns.
- **A value that borrows and has something to release, as a statement, is `Disposable`.** Its turn ends with its `using` block, and holding it across an `await` is a compile error, as in Rust.

**C and C++ get none of this.** The library's manual says which thread may use an object, and when it ends.

**Async.** Rust futures run on one tokio runtime, and what Rust needs `Send` for follows `parallel()`'s rules. A slow call holds its thread, as in Rust.

**Failures.** A Rust panic becomes a PHP# exception and, in a callback, the reverse. A Go panic on its own goroutine ends the program.

**One file.** Crates, Go modules and C or C++ sources are linked into the app. A conda-forge library is a shared one, so it stays beside it.

**Rejected:**

- **C only through Rust crates,** as revision 8. That is a wrapper.
- **Checking C at run time,** as revision 5.

**Tasks,** each complete: C and C++ once #th_ika7yk3twbiz compiles classes, Rust after #th_wiuvoywillt3, then Go.

## Verification

| System | Check | Expected |
| --- | --- | --- |
| Mapping | import SQLite, libpq, zlib, zstd, libcurl, RE2, `reqwest` and `goldmark` | each item is imported, or named with its reason |
| SQLite | bind two texts with `SQLITE_TRANSIENT` in a loop, a blob, an int and a null, then read them | the same values |
| libpq | the program above, on a real Postgres | every name |
| zlib, zstd | pack and unpack 1 MB | the same bytes |
| libcurl | fetch a page with `curl_easy_setopt` and a callback that keeps the body | the page |
| RE2 | build a pattern with and without options, match, read its groups through `StringView`, and call a C++ function that throws | the groups, then the exception |
| `headers` | a `libpq` line without it | a compile error that lists the package's headers |
| The app's own C | `pricer.h` and `pricer.c` | its answer |
| A lent value | keep `rusqlite`'s row after its callback | `InvalidOperationException` |
| One server | a handler writes through one `rusqlite` connection in a loop over its rows, and uses one `goldmark` renderer, 64 clients | right answers, and ThreadSanitizer silent |
| Memory | 1,000,000 Rust and Go objects | flat |
| Load | instructions of a request to a handler that returns a constant text | at most 1,000 more than from a Rust handler. A stand-in took 770 |

## Done when

Before the push to `master`, on the `sharp` its CI run built, with no Rust, Go or C compiler installed:

1. A new app with the `axum` program above builds and answers "Hello".
2. Each check above gives its expected result, with no wrapper.
3. A save that changes no use of a package is as fast as without it.

## Revisions

- 1 to 5: C from headers, checked at run time. 6 to 8: C through crates. 9: C from headers, with plain pointers.
- 10: `headers`, C++ overloads, a macro's value, and how long C may read a text.
