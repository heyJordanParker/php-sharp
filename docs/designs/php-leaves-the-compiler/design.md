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

Every other line stays. The `composer.json` lines go first, with #th_mxoecvugml7a.

`sharp/README.md` documents four more things an app does today, and they change:

| Today | After |
| --- | --- |
| A project's own plain `.php` file runs, such as `php artisan queue:work` | No, as approved in #th_ika7yk3twbiz-752. The app writes a PHP# program that calls the package, such as `app/Artisan.sharp` over Laravel's console, and starts that |
| An app sets PHP's settings in `php.ini` | No file. `[server]` already holds `heap-hard-limit`, `request-timeout` and `max-request-body-size`, which cover memory, time and upload size. A package's `ini_set` and `ini_get` work and start from `php.ini-production` |
| An app's image adds a PHP extension of its own | No. An extension is machine code for PHP's engine. The build refuses a package that calls its functions, as approved in #th_ika7yk3twbiz-752 |
| In development, a request after an edit runs the edited code, through `sharp.compile_command` | Yes, through `sharp watch`: a request that arrives after a save waits for that build. The setting goes |

### Precedent

```diff
+ - The native compiler: Swift's. Counted objects, buffers written in place by their one holder, generics
+   compiled per type, and LLVM's machine code.
+ - Extension hosts: Swift's macro plugins, native programs the compiler starts and sends messages.
```

Deviations, each forced by what PHP# promises today:

- **Overflow throws,** since code can catch `OverflowException`. It costs `fib(30)` 4.4 ms against 4.2.
- **Cycles of objects are collected,** by PHP's own algorithm. Only a class that can reach itself takes part.
- **Imported PHP compiles too.** That part copies HipHop, which compiled all of Facebook's PHP to one native program and served the site with it. A value of no known type carries its type at run time. Tables made at build answer a class, a function or a file named in a string, and `Reflection` ([its paper](https://dl.acm.org/doi/10.1145/2384616.2384658), 3.3). It refused `eval`, as this does. Facebook [replaced it in 2012](https://engineering.fb.com/2012/11/29/open-source/speeding-up-php-based-development-with-hiphop-vm/) with an engine that compiles while it runs and sees each value's type, once that engine was as fast. So HipHop shows this can be built and can serve a large site. It doesn't show that package code beats today's PHP engine, and only a measurement can.

### API changes

```diff
- - .sharp/, the compiled project the runtime reads.
+ - bin/<platform>/<name>, the project's one executable for that platform.
```

**One file holds every program of the project.** With no program named, it starts what `sharp run` starts: `app/Web.sharp`, else `app/Commands.sharp`. Given another program's path first, it runs that one, with the arguments `sharp run` takes:

```sh
shop --urls http://0.0.0.0:8080                # the web app
shop app/Artisan.sharp queue:work              # a second container of the same image
shop app/Console/Import.sharp data.csv
```

So the server, the worker and the scheduler stay three containers of one image.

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
| starts a `php` program | no: there is no `php` to start, and the package sees that its command is missing |
| includes a PHP file written after the build, or calls `eval`, and the text only returns a value | yes: arrays, plain values, constants, enum cases, `__DIR__` and strings joined to it, such as a cached config |
| the same, and the text runs code | no: the build warns at each such call, and the call throws |

The last row works today, and an app on Laravel meets it in ordinary use:

- **A view compiled on its first request throws.** One compiled before the build works, as `view:cache` leaves it, since a package that asks whether a file of the build exists is told yes.
- **A queued closure throws in the worker,** since the queue stores its source as text. A queued job class works.
- **A PHPUnit mock throws.**

#th_ika7yk3twbiz-752 approved refusing such a package at build. That refuses every Laravel app, since `laravel/framework`, `symfony/routing` and `nesbot/carbon` each hold an `eval`. So this copies .NET NativeAOT, that proposal's Precedent: a call that needs code made while running gives a build warning, `IL3050`, and throws where it runs. This differs from what was approved, so the language owner decides it before the build of task 4.

The run in #th_ika7yk3twbiz-3f67 reached none of the 9 `eval`s, but it started no queued job and had no view, so it doesn't show that apps avoid this row.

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
  Watch a project
+ Sees: a request sent after a save answers once that save's build ends, with the edited page.
```

```text
warning[uncompiled-php]: acme/forms runs PHP code it makes while running. A native program can't, so this
call throws.
  vendor/acme/forms/src/Renderer.php:41
```

```text
UncompiledPhpException: acme/forms runs PHP code it made while running, and a native program
holds only the code that was there at build.
  vendor/acme/forms/src/Renderer.php:41
```

The sizes are examples.

## Architecture

1. **One Precedent:** Swift. HipHop covers imported PHP, which Swift has no case for.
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

**Commands:** `run`, `watch`, `test` and the database commands build a program and run it. An extension host and a package's program each compile to a file. 

**Replacing a running web app** copies HAProxy's master-worker mode. The first process holds the socket and serves nothing. A second process, its child, serves. When the file is replaced, the first process starts itself again from the new file under the same process ID, starts a new child, and the old child finishes its requests and ends. So a container whose first process is the app keeps running. On 12-22 HAProxy 3.2 did this as a container's first process: 40 requests of 3 s each, 20 of them open when it reloaded, all got 200, and process 1 stayed.

**Building:**

- There is one kind of build, always optimized. The runtime and PHP# code compile at `-O2`, and a package's PHP at `-O1`, which runs as fast as `-O2` in the runs below and compiles sooner. A save compiles the changed file and links.
- A developer installs no linker. LLVM's ships in `sharp`, with macOS's stubs and musl. On 12-22 it linked a program for macOS and one for Linux on one Mac, and both ran.
- **A first build of the large test project** compiles its 15,665 package files, which hold 65,435 functions. A stand-in, C with one runtime call or checked operation for every 3 tokens of every 8th file, scales to:

| Compiled for | CPU | Code |
| --- | --- | --- |
| `-O1`, chosen | 443 s | 97 MB |
| `-O2` | 546 s | 98 MB |
| `-Oz` | 413 s | 34 MB |

  So about 2 minutes on CI's 4 cores if each is as fast as the test host's. The stand-in repeats itself, so `-Oz` shrinks it more than real code: 65% here, and 16 to 36% on the three paths below. A later build takes a package's objects from sharp's cache, which CI keeps between runs.
- The link of 20,000 methods took 0.13 s.
- **Package code beats the engine on three paths,** written by hand in C as the compiler would write it, with the runtime in its own file (#th_ika7yk3twbiz-3gij). CPU time per call, warm:

| Path | Engine, 0.24.122 | `-O1` | `-O2` | `-Oz` |
| --- | --- | --- | --- | --- |
| `symfony/routing`, the last of 200 routes | 23.85 µs | 2.80 µs | 2.74 µs | 5.04 µs |
| `illuminate/container`, 5 nested dependencies | 6.73 µs | 0.98 µs | 0.97 µs | 1.64 µs |
| `symfony/http-foundation`, request headers | 2.56 µs | 1.35 µs | 1.36 µs | 1.49 µs |

  The hand code leaves out exceptions, time checks and the cycle collector, so these are upper bounds. `-Oz` takes 1.8 times as long as `-O1` on routing, so it is not used.
- **A whole page should get 1.2 to 1.5 times cheaper,** an estimate, since no compiler has written this code yet. The page is Laravel's welcome view with a database session, on `php-http` 0.24.122 (#th_ika7yk3twbiz-3hfq):

| | Warm | First request after a start |
| --- | --- | --- |
| CPU | 1.41 ms | 141 ms |
| Running PHP code | 35.6% | 1.9% |
| Compiling and linking PHP classes | 1.1% | 59.7% |
| PHP functions called | 938 | 1,674 |
| Of them, called once or twice | 634 | 1,223 |

  Only the 35.6% is package code. At the smallest gain above, 1.9 times, the page takes 1.17 ms, and at the largest, 8.5 times, 0.97 ms. This holds only if the rest, such as the kernel, PHP's functions and hash tables, gets no slower in `sharp/runtime`. A native program compiles no class when it starts, so up to 60% of the first request can go. Task 4 measures both on the real compiler before the server is built.

**Rejected:** a tracing collector, at 4.1 times the CPU of counting. Cranelift, whose code is slower. An interpreter for `eval`, which puts PHP back. A reader of values isn't one: it calls nothing and declares nothing, as a JSON reader does.

**Tasks,** each finishing its area. The last ships them all:

1. The language: #th_ika7yk3twbiz.
2. Tasks at once, and attributes: #th_wiuvoywillt3, after 1.
3. The standard library: #th_u5zk27mnsqzl. Its Rust bodies start at once.
4. Packages and PHP's functions: #th_kx3g52rdctdx. The functions start at once. Its first result is one package's test suite, compiled, against the CPU time of the release before. If that is slower, the design comes back before more of 4 is built. Before 5 starts, 4 also runs one whole page of a package-heavy app inside a console program, which needs no server: its first request and a warm one, against the same release. If either is slower, the design comes back.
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
| Replacing a running app | the file replaced in a container whose first process is the app, with 1,000 requests open or arriving | every one answers 200, and the container keeps running |
| Programs | the web template with a console program and a worker, as three containers of one image | each runs |
| Memory | 1,000,000 cycles, and 1,000,000 requests | flat |

## Done when

On the published release, on macOS and both Linux archives:

1. A new console app and a new web app each build, and run from their file in an empty container.
2. CPU time beside Rust: hello at most 1.2 times, `fib(30)` 1.3, the word count 1.5. By hand: 0.8, 1.2, 1.45. Peak memory at most twice.
3. Each check above gives its expected result.
4. Every production project we serve builds, passes its tests, and runs its server, worker and scheduler from its file. A page of each takes no more CPU than on the release before.
5. A build after a one-line edit is no slower than on the release before. A first build of the large test project takes at most 4 minutes on CI's 4 cores, and its file is at most 195 MB: the 87 MB PHP binary and the 108 MB of package PHP files it replaces.
6. `git ls-files Zend main TSRM sapi ext` prints nothing, and no archive holds `php-http`.
7. `docs/spec.md` and `docs/v1.md` no longer describe PHP's engine.
8. With the web template served in a Linux container by `sharp watch`, from a folder a Mac shares, a `sharp build` on the Mac with nothing changed, and one after an edit, each leave every request for the next 30 s answering 200. After the edit, the container's own build brings the edited page.

## Revisions

- 1: one release replaces the whole engine, in place of a native build behind a key.
- 2: HipHop in place of KPHP, one file for every program, what `sharp/README.md` documents and changes, a build warning for code made while running, HAProxy's way to replace a running app, numbers for a first build and for the speed of package code, which compiles at `-O1`, and a whole page, profiled on today's engine and measured again before the server is built.
