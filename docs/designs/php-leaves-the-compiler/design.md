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
+ - A PHP# developer can publish a project as its one file, inside the project's folder with the files the app reads.
```

Every other line stays. The `composer.json` lines go first, with #th_mxoecvugml7a.

`sharp/README.md` documents four more things an app does today:

| Today | After |
| --- | --- |
| A project's own plain `.php` file runs, such as `php artisan queue:work` | Yes, with the same command. #th_ika7yk3twbiz-752 approved dropping it, but `artisan` is such a file, and without it Laravel's scheduler and `queue:listen` start nothing. PHP# code still can't name one. This differs from what was approved, so the language owner sees it in the proposal |
| An app sets PHP's settings in `php.ini` and `conf.d` | Yes, from the same files in `$PHP_INI_DIR`, which the runtime image keeps. A setting of PHP's engine alone, such as `opcache.enable`, does nothing |
| In development, a request after an edit runs the edited code, through `sharp.compile_command` | Yes, through `sharp watch`: a request that arrives after a save waits for that build. The setting goes |
| An app's image adds a PHP extension ours doesn't hold | **No.** An extension is machine code for PHP's engine. The build refuses a package that calls its functions, as approved in #th_ika7yk3twbiz-752 |

The last row is the only thing an app loses.

### Precedent

```diff
+ - The native compiler: Swift's. Counted objects, buffers written in place by their one holder, generics
+   compiled per type, and LLVM's machine code.
+ - Extension hosts: Swift's macro plugins, native programs the compiler starts and sends messages.
```

Deviations, each forced by what PHP# promises today:

- **Overflow throws,** since code can catch `OverflowException`. It costs `fib(30)` 4.4 ms against 4.2.
- **Cycles of objects are collected,** by PHP's own algorithm. Only a class that can reach itself takes part.
- **Imported PHP compiles too.** That part copies HipHop, which compiled all of Facebook's PHP to one native program and served the site with it. A value of no known type carries its type at run time. Tables made at build answer a class, a function or a file named in a string, and `Reflection` ([its paper](https://dl.acm.org/doi/10.1145/2384616.2384658), 3.3). It refused `eval`, and the next line covers that. Facebook [replaced it in 2012](https://engineering.fb.com/2012/11/29/open-source/speeding-up-php-based-development-with-hiphop-vm/) with an engine that compiles while it runs and sees each value's type, once that engine was as fast. So HipHop shows this can be built and can serve a large site. It doesn't show that package code beats today's PHP engine, and only a measurement can.

- **PHP code made while running is interpreted.** That copies .NET on iOS, where [Mono's interpreter](https://learn.microsoft.com/en-us/dotnet/maui/macios/interpreter) runs what the app makes while running and the rest is compiled ahead of time.

### API changes

```diff
- - .sharp/, the compiled project the runtime reads.
+ - bin/<platform>/<name>, the project's one executable for that platform.
```

**One file holds every program of the project.** With no program named, it starts what `sharp run` starts: `app/Web.sharp`, else `app/Commands.sharp`. Given another program's path first, it runs that one, with the arguments `sharp run` takes:

```sh
shop --urls http://0.0.0.0:8080                # the web app
shop artisan queue:work                        # a second container of the same image
shop artisan schedule:work                     # a third
shop app/Console/Import.sharp data.csv
```

So the server, the worker and the scheduler stay three containers of one image.

**The file also answers to the name `php`,** as BusyBox answers to each command's name. For a project with packages, `sharp build` writes a link `php` beside the file. Started by that name, it takes PHP's command line: a file, `-r`, `-d` and standard input. `PHP_BINARY` names the link, or the file itself where someone copied it alone.

Laravel's scheduler needs this. `schedule:work` starts `PHP_BINARY artisan schedule:run` each minute, and that starts each scheduled command the same way. `queue:listen` starts its worker so too.

**The files an app reads stay where they are.** `sharp publish` works in the project's folder, as it does today, and an image still holds that whole folder but `.git` and `.env`. So the public folder, `lang/`, Blade templates, `storage/`, the project's own `bin/` scripts and the packages' files keep their paths. A package's `.php` source is among them, and `serializable-closure` reads it for a closure it queues. A console app that reads no file runs from its executable alone.

**The project's folder is the one that holds `bin/`,** and an executable copied out of it takes the folder it is in. `__DIR__`, `__FILE__` and Laravel's `base_path()` start there, so an app writes its views, logs and sessions to the same `storage/` as today.

**An image starts the app by its name.** `sharp publish` links `bin/shop` and `bin/php` to the file for the platform it runs on, and stops if the project has its own file of either name. The runtime image has `/app/bin` first on its `PATH`, and so does an image `sharp publish --container` makes. An app that writes its own Dockerfile changes one line of it, since `php-http` is gone:

```diff lang="dockerfile"
  FROM ghcr.io/heyjordanparker/php-sharp:1.0
  COPY --from=build /app /app
- CMD ["/usr/local/libexec/sharp/php-http", "/app/app/Web.sharp", "--listen", "0.0.0.0:8080"]
+ CMD ["shop", "--listen", "0.0.0.0:8080"]
```

`shop` takes `php-http`'s options. The worker's `php artisan queue:work` and the scheduler's `php artisan schedule:work` stay as they are. An app that made its own link to the image's PHP drops it.

Each platform has its own folder, as Swift's `.build/<triple>/` has. A Mac and a dev container that share a project's folder each build and run their own file, so a build on one leaves the app the other serves running (#th_5meai77hzcj5).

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
+ - A PHP# developer can use a PHP package, with the PHP code it makes while running.
```

| A PHP package | Native |
| --- | --- |
| calls PHP's functions and classes | yes: all 1,724 and 307 of 0.24.121, and those of `gd`, `imagick`, `redis`, `igbinary`, `pgsql` and `excimer`, which are all the ones our images add |
| names a class or a function in a string, uses generators, fibers, references or `Reflection` | yes |
| starts a `php` program, by name or through `PHP_BINARY` | yes: the app's own file, started again |
| includes a file by a path it works out while running | yes. A file that was in the project at build runs compiled, such as a template or a config, route or view cache. Once its text on disk differs, the new text runs, interpreted |
| includes a PHP file written after the build, or runs PHP text with `eval` | yes, interpreted |

An app on Laravel meets the last row in ordinary use, and each case keeps working:

- a view compiled on its first request
- a queued closure, and a cached route written as a closure: both are stored as source text, and `serializable-closure` includes that text
- a PHPUnit mock

**Interpreted code is slower than compiled code, and it must not be slower than today.** PHP's engine interprets too: it compiles a file to its own instructions once, keeps them, and runs them in a loop. The interpreter does the same with the middle form, which each server process keeps until the file changes. So a deploy needs no new step. A page whose views were not cached before the build is held to the CPU time of the release before, in task 4 and in Done when 4.

An app that wants its views compiled caches them between two builds, and the second compiles only them. `sharp run` takes a project's own `.php` file too:

```sh
sharp build && sharp run artisan view:cache && sharp publish
```

#th_ika7yk3twbiz-752 approved refusing a package that makes code while running. #th_ika7yk3twbiz-313p came after it and asks for everything the old builder supports, so this refuses none. The language owner sees this in the proposal too.

### Precedent

Swift's runtime. Counts aren't atomic, since each worker thread has its own objects, as it has its own engine today. Code that `parallel()` runs is compiled again with atomic counts. [counts.md](counts.md) says what is counted. The server keeps php-http's Precedent.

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
+ Sees: "Published bin/shop, 4.1 MB."
  Publish a container image
- Sees: two lines for a platform whose app compiles when a container starts.
  Run an app's image
- Sees: the server start with `/usr/local/libexec/sharp/php-http app/Web.sharp --listen 0.0.0.0:8080`.
+ Sees: the server start with `shop --listen 0.0.0.0:8080`.
  Watch a project
+ Sees: a request sent after a save answers once that save's build ends, with the edited page.
```

The sizes are examples.

## Architecture

1. **One Precedent:** Swift. HipHop covers imported PHP and Mono's interpreter covers PHP made while running, which Swift has no case for.
2. **Each Module's Precedent still holds.** The .NET CLI names every command.
3. **From first principles** it needs each expression's type, the services `main` needs, and each object's holders. The checker stores the first, and works out the second and drops it. The compiler places the third.
4. **Today's Architecture supports it.** One `CheckedProgram` already feeds two back ends, the engine's and Lean's.

```text
app/*.sharp, the library ─▶ checker ─▶ CheckedProgram ─┐
a package's .php ─▶ parser ─▶ declared types ──────────┴▶ middle form ─▶ LLVM ─▶ an object per file
objects + sharp/runtime ─▶ linker ─▶ bin/<platform>/<name>

while running:
PHP text ─▶ the same parser ─▶ the same middle form ─▶ interpreter in sharp/runtime
```

```diff
+ sharp/llvm/build                  LLVM and lld, static, X86 and AArch64
+ sharp/mago/crates/native/         the middle form, the PHP front, LLVM, the link
+ sharp/runtime/                    values, tasks, the server, PHP's functions, the interpreter
  sharp/mago/crates/analyzer/       keeps the services it resolves for main
- sharp/mago/crates/engine/
- sharp/mago/crates/sharp-bridge/   its Lean translation gets its own crate
- ext/sharp/ sapi/ Zend/ main/ TSRM/ ext/
```

**PHP#'s own code:**

- A string is a view into a counted buffer, so `split()` copies no text.
- An async method is an LLVM coroutine on tokio, one thread for each worker.
- A loop and a recursive function check the request's time limit. The `excimer` profiler samples at the same check, as it does at PHP's: its timer sets the flag, and the thread records its own stack at the next check.

**A package's PHP:**

- Only types PHP enforces are trusted. PHPDoc isn't: the checker finds 24,844 errors in the 71 most installed packages.
- Every file compiles, since a string can name any class. A table finds a class by name and a file by path. The file table also holds the project folder's other PHP files, `artisan` among them. Only a package's `include` or a command line reaches them: PHP# code can't name them, and one that doesn't parse throws where it is included, as in PHP. sharp's cache keeps each version's objects.

**PHP made while running:** the interpreter reads the middle form LLVM reads, and calls the same runtime functions on the same values. A class it declares goes into the same tables, so compiled code can hold and call it. HipHop's developers ran one engine and its servers another, and [Facebook named that as a risk](https://engineering.fb.com/2011/12/09/open-source/the-hiphop-virtual-machine/). Here every build holds both, and each PHP test runs through both. The parser and the interpreter are linked only into a project that has packages, so a program of PHP# alone holds neither. Their size and speed are not measured yet, and task 4 measures them.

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

**Rejected:** a tracing collector, at 4.1 times the CPU of counting. Cranelift, whose code is slower. Throwing where a package makes code while running, which stops queued closures, cached closure routes, PHPUnit mocks and any view not cached before the build. LLVM inside the app to compile that code: LLVM for both processors measured 46 MB in #th_ika7yk3twbiz.

**Tasks,** each finishing its area. The last ships them all:

1. The language: #th_ika7yk3twbiz.
2. Tasks at once, and attributes: #th_wiuvoywillt3, after 1.
3. The standard library: #th_u5zk27mnsqzl. Its Rust bodies start at once.
4. Packages and PHP's functions: #th_kx3g52rdctdx. The functions start at once. Its first result is one package's test suite, compiled, against the CPU time of the release before. If that is slower, the design comes back before more of 4 is built. Before 5 starts, 4 also runs one whole page of a package-heavy app inside a console program, which needs no server: its first request and a warm one, against the same release. It runs twice: with its views cached before the build, and with them interpreted. If any of the four is slower, the design comes back.
5. The server, tests, hosts, publish and the switch: #th_zm44aim7crde, last.

## Verification

Until the switch, one CI job runs each test on both builds. Nothing else reaches the native one.

| System | Check | Expected |
| --- | --- | --- |
| Language | the 146 spec examples that run | the same output |
| PHP and PHP# together | `Zend/tests/sharp`, without the 56 files that test the engine itself. A test's PHP compiles as a package's does | the same output |
| PHP made while running | PHP's own `Zend/tests`, without those that test the engine itself, each once compiled and once as text given to `eval` | PHP's expected output, both times |
| PHP's functions | PHP's own tests of each | PHP's expected output |
| Packages | the test suites of the 71 most installed, of which 51 ship one | every test that passes on PHP's engine passes, mocks included |
| Server | the 146 tests of `sapi/http/tests/http.rs` | pass |
| Replacing a running app | the file replaced in a container whose first process is the app, with 1,000 requests open or arriving | every one answers 200, and the container keeps running |
| Programs | the web template with a console program and a worker, as three containers of one image | each runs |
| Laravel | a new app as three containers of one image: a scheduled command and a scheduled closure, a queued closure under `queue:work` and `queue:listen`, a closure route after `route:cache`, a view first compiled on its request, a view changed after the build, a translation from `lang/`, a log and a file session in `storage/`, and `memory_limit` set in `php.ini`. The image is built once by `sharp publish --container` and once by the Dockerfile in `sharp/README.md` | each job runs in its minute, each page answers 200, and a request over the limit ends with PHP's memory error |
| Extensions | `sharp/bin/php-extensions`, which calls each extension our images add, `excimer` among them | pass |
| Memory | 1,000,000 cycles, and 1,000,000 requests | flat |

## Done when

Before the push to `master`, on the macOS build and both Linux archives its CI run built:

1. A new console app and a new web app each build, and run from their file in an empty container.
2. CPU time beside Rust: hello at most 1.2 times, `fib(30)` 1.3, the word count 1.5. By hand: 0.8, 1.2, 1.45. Peak memory at most twice.
3. Each check above gives its expected result.
4. On a test copy of its setup, every production project we serve builds, passes its tests, and runs its server, worker and scheduler from its file. A page of each takes no more CPU than on the release before, deployed by the same steps as before but for the one line that starts the server. A profile of a slow page names the same functions as on the release before.
5. A build after a one-line edit is no slower than on the release before. A first build of the large test project takes at most 4 minutes on CI's 4 cores, and its file is at most 195 MB: the 87 MB PHP binary and the 108 MB of package PHP files it replaces.
6. `git ls-files Zend main TSRM sapi ext` prints nothing, and no archive holds `php-http`.
7. `docs/spec.md` and `docs/v1.md` no longer describe PHP's engine.
8. With the web template served in a Linux container by `sharp watch`, from a folder a Mac shares, a `sharp build` on the Mac with nothing changed, and one after an edit, each leave every request for the next 30 s answering 200. After the edit, the container's own build brings the edited page.

## Revisions

- 1: one release replaces the whole engine, in place of a native build behind a key.
- 2: HipHop in place of KPHP, one file for every program, a build warning for code made while running, HAProxy's way to replace a running app, and numbers for a first build, package code and a whole page.
- 3: PHP made while running is interpreted, in place of throwing. The file answers to `php`, so Laravel's scheduler runs. `php.ini` and a project's own `.php` files keep working. The one loss left is an app's own PHP extension.
- 4: the files an app reads keep their paths, and the design says which folder is the project's. A page whose views are interpreted must be no slower than on the release before.
- 5: `sharp publish` works in the project's folder, as today, so an app's own Dockerfile changes only the line that starts the server. The `excimer` profiler stays.
- 6: every check runs before the push to `master`, and production projects are checked on test copies.
