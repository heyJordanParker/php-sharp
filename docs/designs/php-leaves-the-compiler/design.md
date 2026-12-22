# PHP leaves PHP#'s compiler

The thread is #th_ika7yk3twbiz.

## Problem

Every PHP# program runs on PHP's engine, and its developer pays for that on every run and deploy. `fib(30)` takes 87 ms of CPU against Rust's 3.7, and a word count 347 ms against 69. A release is a 123 to 136 MB download that holds an 87 MB PHP binary.

Source, the language owner, 2026-12-22, in #th_ika7yk3twbiz-313p:
> building the native build means it supports what the old builder supports.

One release replaces the engine whole. Nothing of the native build shows before it, and nothing of PHP is left after it. There is no setting and no second build.

## sharp

`sharp/mago`.

### Capabilities

```diff
- - A PHP# developer can compile a project.
+ - A PHP# developer can build a project into one file that runs with nothing installed.
- - A PHP# developer can publish a project with only what the runtime reads.
+ - A PHP# developer can publish a project as its one file and its public folder.
```

Every other line stays. The `composer.json` lines go first, with #th_mxoecvugml7a. A project's own plain `.php` files stop running, as approved in #th_ika7yk3twbiz-752.

### Precedent

```diff
+ - The native compiler: Swift's. Counted objects, buffers written in place by their one holder, generics
+   compiled per type, and LLVM's machine code.
+ - Extension hosts: Swift's macro plugins, native programs the compiler starts and sends messages.
```

Deviations, each forced by what PHP# promises today:

- **Overflow throws,** since code can catch `OverflowException`. It costs `fib(30)` 4.4 ms against 4.2.
- **Cycles of objects are collected,** by PHP's own algorithm. Only a class that can reach itself takes part.
- **Imported PHP compiles too.** That part copies KPHP: a value of no known type carries its type at run time.

### API changes

```diff
- - .sharp/, the compiled project the runtime reads.
+ - bin/<platform>/<name>, the project's one executable for that platform.
```

Each platform has its own folder, as Swift's `.build/<triple>/` has. A Mac and a dev container that share a project's folder each build and run their own file, so a build on one leaves the app the other serves running (#th_5meai77hzcj5).

`[extension-hosts.<name>]` loses `ini`, which holds PHP's settings.

### Depends on

sharp/runtime, LLVM and its linker. No longer the engine or Composer.

## sharp-runtime

`sharp/runtime`: new, the Rust library in every executable.

### Capabilities

```diff
+ - A PHP# developer can serve a web app from its one file.
+ - A PHP# developer can replace a running web app's file with no request dropped.
+ - A PHP# developer can cap a web app's memory.
+ - A PHP# developer can cap a request's time.
+ - A PHP# developer can use a PHP package whose files are all there at build.
```

| A PHP package | Native |
| --- | --- |
| calls PHP's functions and classes | yes: all 1,724 and 307 of 0.24.121, and those of `gd`, `imagick`, `redis`, `igbinary` and `pgsql` |
| names a class or a function in a string, uses generators, fibers, references or `Reflection` | yes |
| includes a file by a path it works out while running | yes, if the file is in the project's folder at build, such as a template or route cache a package wrote before it |
| includes a PHP file written after the build, or calls `eval`, and the text only returns a value | yes: arrays, plain values, constants, enum cases, `__DIR__` and strings joined to it, such as a cached config |
| the same, and the text runs code | no: the call throws, and names the package, the file and the line. Such as a template compiled on its first request, a mock PHPUnit makes, or a closure a queue stored as text |

The last row works today. #th_ika7yk3twbiz-752 approved refusing it, as a build error. It becomes an error where it runs, since `symfony/routing`, `nesbot/carbon` and `laravel/framework` each hold an `eval` on a path few apps reach, and a build error would refuse every app that installs them. In a full run of our large test project, none of the 9 `eval`s in its packages ran (#th_ika7yk3twbiz-3f67). It included 72 PHP files written after install: 70 only return a value, and the other two are PHP#'s own `.sharp/` files, which go (#th_ika7yk3twbiz-3fkb).

### Precedent

Swift's runtime. Counts aren't atomic, since each worker thread has its own objects, as it has its own engine today. Code that `parallel()` runs is compiled again with atomic counts. The server keeps php-http's Precedent.

### API changes

New: the functions the compiler calls, and the body of each `extern` and of each PHP function.

### Depends on

tokio, and the C libraries PHP itself calls, such as PCRE2, ICU, OpenSSL and libcurl.

## sharp-library

`sharp/composer/library`. This work writes its Module files.

### Capabilities

none

### Precedent

.NET's base class library.

### API changes

none. Its 148 native functions and 36 native methods get Rust bodies.

### Depends on

sharp/runtime.

## Overlaps

The server is `sapi/http`'s, and the natives are `ext/sharp`'s. Both move to `sharp/runtime`.

## UX changes

```diff
  Build a project
- Sees: "Compiled 2 PHP# files into .sharp/."
+ Sees: "Built bin/macos-arm64/shop, 4.1 MB."
  Publish a project
- Sees: "Compiled 2 PHP# files into .sharp/."
+ Sees: "Published publish/shop, 4.1 MB."
  Publish a container image
- Sees: two lines for a platform whose app compiles when a container starts.
```

```text
UncompiledPhpException: acme/forms runs PHP code it made while running, and a native program
holds only the code that was there at build.
  vendor/acme/forms/src/Renderer.php:41
```

The sizes are examples.

## Architecture

1. **One Precedent:** Swift. KPHP covers imported PHP, which Swift has no case for.
2. **Each Module's Precedent still holds.** The .NET CLI names every command.
3. **From first principles** it needs each expression's type, the services `main` needs, and each object's holders. The checker stores the first, and works out the second and drops it. The compiler places the third.
4. **Today's Architecture supports it.** One `CheckedProgram` already feeds two back ends, the engine's and Lean's.

```text
app/*.sharp, the library ─▶ checker ─▶ CheckedProgram ─┐
a package's .php ─▶ parser ─▶ declared types ──────────┴▶ middle form ─▶ LLVM ─▶ an object per file
objects + sharp/runtime ─▶ linker ─▶ bin/<platform>/<name>
```

```diff
+ sharp/llvm/build                  LLVM and lld, static, X86 and AArch64
+ sharp/mago/crates/native/         the middle form, the PHP front, LLVM, the link
+ sharp/runtime/                    values, tasks, the server, PHP's functions
  sharp/mago/crates/analyzer/       keeps the services it resolves for main
- sharp/mago/crates/engine/
- sharp/mago/crates/sharp-bridge/   its Lean translation gets its own crate
- ext/sharp/ sapi/ Zend/ main/ TSRM/ ext/
```

**PHP#'s own code:**

- A string is a view into a counted buffer, so `split()` copies no text.
- An async method is an LLVM coroutine on tokio, one thread for each worker.
- A loop and a recursive function check the request's time limit.

**A package's PHP:**

- Only types PHP enforces are trusted. PHPDoc isn't: the checker finds 24,844 errors in the 71 most installed packages.
- Every file compiles, since a string can name any class. A table finds a class by name and a file by path. The file table also holds the project folder's other `.php` files, which only a package's `include` reaches: PHP# code can't name them, and one that doesn't parse throws where it is included, as in PHP. sharp's cache keeps each version's objects.

**PHP's functions:** the answer must be PHP's. Crates answered differently for 30 of the 73 functions run (#th_ika7yk3twbiz-3cd1). So a function PHP answers from a C library calls that library, and any other is PHP's algorithm in Rust. Regular expressions call PCRE2, as PHP does.

**Commands:** `run`, `watch`, `test` and the database commands build a program and run it. An extension host and a package's program each compile to a file. A running web app starts its new file, hands it the socket and finishes its own requests, as nginx upgrades.

**Building:**

- There is one kind of build, always optimized. A save compiles the changed file and links.
- A developer installs no linker. LLVM's ships in `sharp`, with macOS's stubs and musl. On 12-22 it linked a program for macOS and one for Linux on one Mac, and both ran.
- 20,000 generated methods took 72 s of CPU to optimize, once, over every core. Their link took 0.13 s.

**Rejected:** a tracing collector, at 4.1 times the CPU of counting. Cranelift, whose code is slower. An interpreter for `eval`, which puts PHP back. A reader of values isn't one: it calls nothing and declares nothing, as a JSON reader does.

**Tasks,** each finishing its area. The last ships them all:

1. The language: #th_ika7yk3twbiz.
2. Tasks at once, and attributes: #th_wiuvoywillt3, after 1.
3. The standard library: #th_u5zk27mnsqzl. Its Rust bodies start at once.
4. Packages and PHP's functions: #th_kx3g52rdctdx. The functions start at once.
5. The server, tests, hosts, publish and the switch: #th_zm44aim7crde, last.

## Verification

The excepted package tests are listed by name before the native run, from a log of each `eval`, include and started program on PHP's engine. Each `eval` or include among them must end in `UncompiledPhpException`. 340 of the 4,401 test files make a PHPUnit mock, so most of the list is mocks.

Until the switch, one CI job runs each test on both builds. Nothing else reaches the native one.

| System | Check | Expected |
| --- | --- | --- |
| Language | the 146 spec examples that run | the same output |
| PHP and PHP# together | `Zend/tests/sharp`, without the 56 files that test the engine itself. A test's PHP compiles as a package's does | the same output |
| PHP's functions | PHP's own tests of each | PHP's expected output |
| Packages | the test suites of the 71 most installed, of which 51 ship one | every test that passes on PHP's engine passes, except one that runs code made while running or starts a `php` program |
| Server | the 146 tests of `sapi/http/tests/http.rs` | pass |
| Memory | 1,000,000 cycles, and 1,000,000 requests | flat |

## Done when

On the published release, on macOS and both Linux archives:

1. A new console app and a new web app each build, and run from their file in an empty container.
2. CPU time beside Rust: hello at most 1.2 times, `fib(30)` 1.3, the word count 1.5. By hand: 0.8, 1.2, 1.45. Peak memory at most twice.
3. Each check above gives its expected result.
4. Every production project we serve builds, passes its tests and serves from its file.
5. A build after a one-line edit is no slower than on the release before.
6. `git ls-files Zend main TSRM sapi ext` prints nothing, and no archive holds `php-http`.
7. `docs/spec.md` and `docs/v1.md` no longer describe PHP's engine.
8. With the web template served in a Linux container by `sharp watch`, from a folder a Mac shares, a `sharp build` on the Mac with nothing changed, and one after an edit, each leave every request for the next 30 s answering 200. After the edit, the container's own build brings the edited page.

## Revisions

- 1: one release replaces the whole engine, in place of a native build behind a key.
