# An app imports packages written in C, C++, Rust and Go

The thread is #th_waih5n3tcs6d.

## Problem

A PHP# app can't use a library written in C, Rust, C++ or Go. PHP's own bridge takes 82 to 87 ns a call, and Rust calls C in 1.15. So a big app can't be built on a fast Rust web framework.

Source, the language owner, who started the work on 12-22:

> The purpose of this is to be able to build a web server base on a great Rust MVC package (for exmaple), not to optimize CLI apps

> no fucking wrappers should be required OBVIOUSLY

> I want the minimum surface area so those 3rd party plugins can work, not lower level code that turns off our safety

> if a dependency is SUPPORTED, it's just a depedency

## sharp

`sharp/mago`.

### Capabilities

```diff
+ - A PHP# developer can use a Rust crate, a Go module, or a C or C++ library as a package.
+ - A PHP# developer can state what a C or C++ header leaves out, to use a function `sharp` has no notes for.
+ - A PHP# developer can see which parts of a package PHP# leaves out, and why.
```

### Precedent

```diff
+ - Packages in other languages: Swift's importer. The compiler reads a library's own declarations and shows
+   them as the language's types. API notes say what a C header can't.
```

Deviations:

- **No unsafe types.** Swift gives an unclear pointer as `UnsafePointer`. PHP# leaves the item out.
- **Rust and Go** have no importer in Swift. They get the same one, fed by `rustdoc` and Go's type checker.

### API changes

Every package is a line in `[dependencies]`:

```toml
[dependencies]
axum = { crate = "^0.8" }                  # takes Cargo's `features` too
goldmark = { go = "github.com/yuin/goldmark", version = "^1.8" }
sqlite = { path = "packages/sqlite" }      # C or C++ sources, a crate or a Go module
openssl = { system = "ssl", headers = ["openssl/ssl.h"] }

[target.linux-64.dependencies]
pq = { lib = "packages/linux-64/libpq.a", headers = ["libpq-fe.h"] }
```

`sharp add package --crate axum` and `--go <module>` write the line.

**The app imports it by its key, and names stay as the package spells them,** so its own documentation applies. Only a namespace gets a capital first letter.

```csharp
public async void main()
{
    const app = new Router().route("/", Routing.get(() => "Hello"));
    const listener = (await TcpListener.bind("0.0.0.0:8080")).unwrap();
    (await Axum.serve(listener, app)).unwrap();
}
```

**No syntax is added.** Each type becomes one PHP# has:

| In the package | In PHP# |
| --- | --- |
| integer, float, bool | the same. A value out of range throws `ArgumentOutOfRangeException` |
| text, bytes | `string`, `Bytes`. C and Go text that is no UTF-8 throws |
| `Vec`, slice, `std::vector`, a map | `List`, `Map`, copied |
| `Option`, a pointer that may be null | `T?` |
| Rust `Result`, Go `(T, error)` | `Result<T, E>` |
| tuple, several Go results | tuple |
| plain data struct, enum, constant | `struct`, enum, `const` |
| any other type | a class |
| trait, Go interface, C++ abstract class | an interface a PHP# class can implement |
| closure, function pointer | a function value |
| generic, template | a generic, filled with the types the app uses |
| `async fn` | an `async` method |
| `Duration`, a path, an IP address | `Duration`, `string`, `Ip` |
| a `Serialize` or `Deserialize` bound | any value `Json` can write or read |

**What stays out:** a union, a C variadic function, a macro the caller must invoke, Go's `any`, and a pointer nothing explains. Using one is a compile error with its reason.

**A C header doesn't say what a pointer is.** `sqlite3_open(const char *, sqlite3 **)` doesn't say that the second is filled in, or that `sqlite3_close` frees it. A wrong guess corrupts memory, so nothing is guessed. Swift reads these facts from API notes, and so does PHP#:

- `sharp` ships notes for C libraries, SQLite and libpq first. The app writes nothing for them.
- In another library, a function whose header is clear works at once, about half of them in SQLite and libpq. For the rest, the error names the missing fact, and the project states it in `<key>.apinotes`, Clang's format with three more keys: an out value, a callback's context, and a function that frees.

**An imported item has `uses any` with no line written.** An `extern` line narrows it, as for a plain PHP package.

### Depends on

sharp/runtime, and Clang, Rust or Go for a project that needs it. `sharp restore` downloads the version this `sharp` was tested with into its cache, once. The developer installs nothing.

## sharp-runtime

`sharp/runtime`.

### Capabilities

none

### Precedent

Swift's runtime, unchanged. An imported object is freed when its last holder goes.

### API changes

New: an object that holds a foreign value, its free function and its owner, and a task any thread can poll.

### Depends on

unchanged

## Overlaps

`[dependencies]` and `sharp.lock` belong to `crates/packages`. Cargo and Go choose versions within their language, and `sharp.lock` keeps their result. `exclude-newer` and `[advisories]` check it, by the dates both registries give and OSV's advisories.

## UX changes

```diff
  ## Install the packages
+ Sees: the first time, "Downloaded Rust 1.97.1 for axum, 520 MB.", and the same for Go and Clang.
  ## Add a package
+ Sees: `sharp add package --crate axum` prints "Added axum ^0.8 to sharp.toml.", and exits 0.
  ## Build a project
+ Sees: "axum: 264 of 294 items imported. `sharp list package axum` names the rest."
```

## Architecture

1. **One Precedent:** Swift's importer.
2. **Each Module's Precedent still holds.** pixi names the tables, .NET the commands.
3. **From first principles** it needs a package's declarations, which its compiler knows, and each value's owner and thread, which Rust's types and C's notes state.
4. **Today's Architecture supports it.** The checker already reads plain PHP packages' declarations. Only the native build can link the result, so this follows #th_ika7yk3twbiz.

```text
package ─▶ rustdoc JSON │ Clang │ go/types ─▶ importer ─▶ declarations ─▶ checker
                                                      └▶ glue ─▶ its own compiler ─▶ .a ─▶ linker
```

```diff
+ sharp/mago/crates/importer/   one mapping, three readers, each one's glue, and the notes
  sharp/mago/crates/packages/   the new keys, and each language's lock inside sharp.lock
```

**Glue** is built again only when a version or a used generic changes. All crates build as one Cargo project, and all Go modules as one archive, since two don't link. An error in a generic is reported at the PHP# call.

**Safety:**

- **A borrowed value keeps its owner alive.** Changing the owner meanwhile throws `InvalidOperationException`, as Rust's `RefCell` panics.
- **A method that takes `self` empties the object.** A later use of that local is a compile error, and one through another holder throws.
- **A value a Rust API needs `Send` for follows `parallel()`'s rules,** a handler's lambda too, except that it may be `async` and have effects. Its counts are atomic, as `parallel()`'s are.
- **C, C++ and Go objects stay on their thread.**

**Async.** Rust futures run on one tokio runtime inside the glue. A Rust framework polls a PHP# handler on its own threads, and PHP#'s I/O wakes it from there.

**Failures.** A panic or a C++ exception becomes a PHP# exception. A PHP# exception in a Rust, C++ or Go callback crosses as that language's own, so the server runs on. C can't carry one, so there it ends the program with exit 101. So does a Go panic on a goroutine the package started, which Go can't catch.

**Linux.** The native build links musl, where a Go archive crashes at start (exit 139), because musl doesn't pass it the program's arguments. `sharp`'s start code will pass them, which fixed it in a test. A static program can't load a `system` library, so an app with one links glibc and needs that library where it runs.

**Rejected:** guessing what a C pointer means. Running handlers on PHP#'s own threads, which costs two thread changes a request.

**Tasks,** each complete, after #th_u5zk27mnsqzl:

1. C: the keys, the importer, `lib`, and the notes for SQLite and libpq.
2. Rust, after #th_wiuvoywillt3.
3. Go.
4. C++.
5. `system`.

## Verification

The bars are the calls measured by hand in #th_waih5n3tcs6d-3m6n: SQLite 267 ns, RE2 67 ns, `reqwest` 37.5 µs, `goldmark` 4.0 µs.

| System | Check | Expected |
| --- | --- | --- |
| Mapping | import `reqwest`, `axum`, `goldmark`, RE2, SQLite and libpq | each item is imported, or named with its reason |
| C | open, bind, step and close on SQLite, then text that is no UTF-8 | rows, then the exception |
| C, no notes | import zlib, then add the note an error names | the error, then it works |
| Rust | `reqwest` posts a PHP# object as JSON | the server gets its fields |
| Ownership | send a request twice, and change an owner while its value is held | a compile error, then the exception |
| Threads | an `axum` handler changes a captured list | `parallel-shared-write` |
| Memory | 1,000,000 objects of each language, under AddressSanitizer | flat, no report |
| Failures | a handler throws 1,000 times | the next request answers 200 |
| One program | all six, on macOS and in an empty Linux container | runs |
| Load | `axum` with a PHP# handler, a plain page and 10 KB of JSON | within 10% of a Rust handler in requests per second, CPU and p99 |

A load test on hand-written glue is due 12-24. A miss changes the threads here before task 2.

## Done when

Before the push to `master`, on the `sharp` its CI run built, on a machine with no Rust, Go or C compiler:

1. A new app with the `axum` program above builds and answers "Hello".
2. The app has no wrapper, declaration or notes for any of the six packages.
3. Each check above gives its expected result.
4. A save that changes no use of a package is as fast as without it.

## Revisions

- 1: the first.
- 2: says that a C library without shipped notes needs some written, and checks one.
