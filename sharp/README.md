# PHP#

PHP# is a fork of php-src that keeps running plain PHP and adds a second dialect, PHP#, with a syntax of its own and compile-time type safety. A PHP# file compiles to the same engine as plain PHP, so the two call each other freely.

The approved language rules live in [docs/spec.md](../docs/spec.md), and the reason behind each language decision lives in [docs/decisions/](../docs/decisions/).

## Branches

- `master` is PHP#'s only line and the default branch of `heyJordanParker/php-sharp`. It starts at the upstream tag `php-8.5.12`, and all work lands on it directly.
- Upstream's other branches, such as `PHP-8.5`, are read-only mirrors. Upstream's own `master` is reached through the `upstream` remote.
- Upstream is merged into `master`, never rebased. Moving to a newer 8.5.x release means merging that release's tag.
- PHP# owns `sharp/`, `ext/sharp/`, `Zend/tests/sharp/`, `.github/workflows/`, `.github/actions/setup-lean/`, `.github/SECURITY.md`, `.github/ISSUE_TEMPLATE/`, `README.md`, `docs/spec.md`, `docs/decisions/` and `docs/php-src.md`. Everything else is an engine file.
- A merge from upstream meets conflicts only in engine files a feature had to change, and in the upstream files PHP# replaced or deleted: `README.md`, the forms in `.github/ISSUE_TEMPLATE/`, and php-src's own workflows, actions and scripts under `.github/` and `.circleci/`, which test platforms PHP# doesn't run on. Each of those keeps PHP#'s side, a deleted file staying deleted.

## Commands

Run every command from the repository root.

```sh
sharp/bin/check                 # the checks a pull request's required jobs run, on this machine
sharp/bin/check mago-checks     # only these gates of it, by name
sharp/bin/build-mago --engine --debug # build the debug engine sharp/bin/test runs, sharp/build/<os>-<arch>/sapi/cli/php
sharp/bin/build --linux         # build the Linux engine in the sharp/docker/ image, installed into its install/
sharp/bin/build --linux --clean # rebuild it from scratch
sharp/bin/build-mago            # build sharp/mago/ as cargo test does, and sharp/build/<os>-<arch>/mago/debug/sharp
sharp/bin/build-mago --release  # build sharp/build/<os>-<arch>/mago/release/sharp, the sharp every platform ships
sharp/bin/build-mago --profiling --features dhat-heap # build that sharp with line tables, as profiling/sharp, for dhat
sharp/bin/build-mago --crate mago-orchestrator # run one crate's tests, then its clippy
sharp/bin/test                  # run the PHP# suite, Zend/tests/sharp/, in its four modes
sharp/bin/test --linux          # run it in the sharp/docker/ image, on Linux
sharp/bin/test Zend/tests/foo   # run these tests or directories instead
sharp/bin/test --bless Zend/tests/sharp/Tests/New.sharp # write what the program prints into its .run.stdout
sharp/bin/test --shard 2/3      # run the second of three slices of the PHP# suite instead, balanced by their seconds
sharp/bin/test --census         # also check every write and comparison of a field that holds a PHP# mark
sharp/bin/test --spec           # also compile and run every code example in docs/spec.md and README.md
sharp/bin/test --differential   # also check that php -l compiles every Zend/tests/sharp/*/*.sharp file
sharp/bin/test --phpunit        # also run the PHP# test class in sharp/phpunit/ under PHPUnit
sharp/bin/test --linux --upstream # run Zend/tests but Zend/tests/sharp, ext/reflection, ext/tokenizer and ext/opcache, without opcache
sharp/bin/test --mago           # run sharp/mago/'s workspace tests
sharp/bin/php-extensions gd zip # check that php -m lists each PHP extension, and call into each one
```

Every build and test runs as many jobs at once as `sharp/bin/jobs` prints: `CARGO_BUILD_JOBS` when it is set, or else 6, or the machine's cores when it has fewer. `sharp/bin/build`'s `make` and the cargo build of `ext/sharp` it runs, `sharp/bin/build-mago`'s cargo, `sharp/bin/test`'s `run-tests.php` workers and test threads, and `sharp/bin/spec`'s compiles read it. The build host has 20 cores and 128 GiB, and runs other builders' work and the runner's jobs beside each run, so 6 keeps one run from taking the machine. Its `~/.cargo/config.toml` sets `[build] jobs = 6`, so a bare `cargo` command there runs the same 6.

Each run of `sharp/bin/build`, `build-mago`, `test`, `bench`, `check` and `tag` appends one JSON line to the build record, `${XDG_STATE_HOME:-$HOME/.local/state}/php-sharp/builds.jsonl`, and one line for each of its steps: a configure, a make, a cargo build, a part of `sharp/bin/test`, a gate of `sharp/bin/check`. `sharp/bin/record` writes every line, so a step's `parent` is its run's `id`, and the checkout, every worktree and the `sharp/docker/` image, which `sharp/docker/run` mounts the folder into, write the same file. A container's processes are no children of the record that starts it, so `sharp/docker/run` reads the container's CPU time and peak memory, page cache included, from its cgroup as it ends, and they add to that record's line and to each record above it. Only a run's top-level record reads git, and each step under it writes the branch and commit that record read. A line holds `id`, `parent`, `name`, `argv`, `checkout`, `branch`, `commit`, `host`, `cpu`, `cores`, `load`, `start` and `end` in UTC, `wall_s`, `cpu_s`, `peak_mib`, `exit`, and `ci` with the run and job in CI, where each job uploads its file as its `build-log-<job>-<index>` artifact. The file is only appended to, so when a time regresses or a build breaks, its lines say when it started and on which tree. Nothing reads it to decide what to build or run.

PHP#'s server, php-http, runs PHP threads in one process, so `sharp/bin/build` builds the one engine thread-safe, with `--enable-zts --enable-embed --disable-zend-signals`, as docker-library's `zts` images do, so php-http links its `libphp`. On Linux it builds every target and installs them into the build's `install/`. On macOS it builds only `sapi/cli/php` and `sapi/phpdbg/phpdbg`, which the suites run, and no `libphp` and no install. Apple silicon has no thread-safe JIT, as `ext/opcache/config.m4` warns, so on macOS `sharp/bin/test` runs the suite without opcache alone, on the one arm64 engine, and leaves opcache's shared memory and both JITs to Linux, whose opcache code is the same. `--linux` runs all four modes.

`sharp/bin/test` first compares the version the built engine prints in `php --ri sharp` with the release version, the root package's `version` in `sharp/mago/Cargo.toml`, and checks that the engine is thread-safe, and refuses to run until `sharp/bin/build` rebuilds an engine that differs. `--upstream` runs on Linux alone, where `sharp/baseline/linux` holds the results `UPSTREAM_AND_HOSTS` compares with.

The engine runs only `.sharpc` files that `sharp build` wrote. So before any test runs, `sharp/bin/test` builds `sharp` from `sharp/mago/` with `sharp/bin/build-mago`, into `sharp/build/<os>-<arch>/mago/debug/`, as `sharp/bin/bench` and CI do, and runs `sharp build` on `Zend/tests/sharp/`, a project shaped like an application: its `composer.json` maps each fixture namespace to its folder, its `vendor/` holds the packages its `composer.lock` pins, a copy of `sharp/composer/` among them, and the compile writes its `.sharp/` folder. Composer keeps an earlier run's copy of `sharp/composer/` while the lock is unchanged, so the run reinstalls that one package when its copy differs from `sharp/composer/`, and the install then dumps the autoloader, which runs the package's plugin. The fixtures sit in folders below `Zend/tests/sharp/`, never beside a test, since `run-tests.php` writes each test's script beside it, where Composer's loader would take it for a class. cargo rebuilds only what changed, so a run after a checker change tests that change. It builds what `cargo test --workspace` builds, in the dev profile `sharp/mago/Cargo.toml` explains, so the tests and `sharp/bin/test` share one build. `Zend/tests/sharp/mago.toml` makes the `.sharp` fixtures, the plain PHP classes and functions they call, in `Zend/tests/sharp/harness/`, and the packages in `vendor/`, the standard library among them, one checker project. A fixture the checker refuses fails the run, because a refusal is Mago's to test. Tests that build their own project, such as the refusal tests, find `sharp` in `TEST_MAGO_EXECUTABLE`.

Each run points `TMPDIR` at a folder of its own and removes it when the run ends, after it stops `run-tests.php`, its workers and their tests when the run ends early, as on SIGTERM, so no file a test writes in the temporary folder reaches another run.

`--differential` checks that every `.sharp` fixture `sharp build` accepted makes `php -l` print nothing but "No syntax errors detected", so a compile warning or deprecation also fails the run.

`--phpunit` installs `sharp/phpunit/`, a Composer project that requires `sharp/composer/` and the PHPUnit version its `composer.lock` pins, into an empty `vendor/`, because Composer keeps an earlier run's copy of `sharp/composer/` while the lock is unchanged. It compiles it with the `sharp` it built, and runs its tests with the engine under PHPUnit twice: in one process, and with `--process-isolation`. Its PHP# test class extends PHPUnit's `TestCase` and declares a test module, so the run fails when the test module does not apply in PHPUnit's process, in the child process of `#[RunInSeparateProcess]`, or before the test's own `Before` method. It needs `composer` on the path, which the `sharp/docker/` image installs.

`sharp/bin/test` runs the suite in the four ways production runs the engine, as every pull request's CI does: without opcache, in opcache shared memory with each test twice in one process, under `opcache.jit=function`, which compiles each function of a file as the file loads, and under `opcache.jit=tracing`, with every hot counter at 1. So a test written once runs under each JIT, and no test copies another to set a JIT of its own. Each expects the output of the run without opcache. A test whose output depends on the whole optimizer, such as a count of oplines the JIT left to the VM, sets `opcache.optimization_level=0x7FFEBFFF` in its `--INI--` section. The run of the whole suite then runs the whole-project proof of `sharp convert`.

A behavior test of PHP# is a PHP# program: `Zend/tests/sharp/Tests/<Name>.sharp`, whose class declares `main` and prints through the `Sharp.IO.Console` its constructor takes, beside `Zend/tests/sharp/Tests/<Name>.run.stdout`, which holds what it prints. The fixture project's compile compiles it with the fixtures. `sharp/bin/test` runs it as PHP runs a program, `php <flags> Zend/tests/sharp/Tests/<Name>.sharp`, in each mode the `.phpt` tests run in, with the flags `run-tests.php` gets in that mode, and compares its standard output with the `.run.stdout`: under `--repeat 2` the engine prints `Executing for the first time...`, the output, `Finished execution, repeating...` and the output again, so the test expects that. A program whose output differs fails with a diff, and so does one with no `.run.stdout`. A program runs under the 120 s limit `run-tests.php --set-timeout` gives a `.phpt` test, and one still running at it is stopped and fails with a line that names the limit. `sharp/bin/test --bless <tests>` writes what each program printed in the run without opcache into its `.run.stdout`, and the modes after it compare with that. A program is a test like a `.phpt` file: its path selects it, and it joins the run's units, the slices of `--shard`, the conflict keys of its folder's `CONFLICTS` file and the run's report.

`--shard <i>/<n>` runs only the i-th of n slices of the tests under `Zend/tests/sharp/`, so n runs with the same flags run each test once, as CI's jobs do. The slices balance by the seconds `sharp/baseline/seconds` lists, which CI's slow-test summaries measured: a test's seconds summed over the modes, and the proof of `sharp convert`, which holds its slice alone while it runs, so it weighs its seconds times the workers. A test the file doesn't list weighs 1. Each item, heaviest first, goes to the slice that weighs least so far, so every slice computes the same split, and one of them runs the proof. A test that runs past 10 seconds belongs in the file. A run with `--shard` fails when the file lists a test that isn't there, with or without `--mago`, so a renamed test is measured again under its new name instead of weighing 1. `sharp/bin/spec --shard <i>/<n>` takes every n-th example instead.

`--mago` runs `sharp/mago/`'s workspace tests: every test binary `sharp/bin/build-mago` builds, from its package's folder as `cargo test` runs it. With `--shard <i>/<n>`, it runs the i-th of n slices of all the binaries' tests, which balance by the seconds `sharp/baseline/seconds` lists for each test of 1.5 s or more on Linux, under its binary's source file and its name, as `sharp/mago/tests/main.rs::compile::<name>`. A binary runs its tests on as many threads as the run's jobs, so it takes the longer of its longest test and its tests' seconds over the threads, and each test, heaviest first, goes to the slice whose time that grows least. A binary runs its slice by skipping the other tests by exact name, which libtest and `libtest-mimic` both take. A binary that can't list its tests fails the run. Every script under `sharp/bin/` that builds `sharp/mago/` builds it through `sharp/bin/build-mago`, into the checkout's one `sharp/build/<os>-<arch>/mago/`, and after each build that passed it deletes every unit of a profile folder no build's messages name, so the folder stays the size of one fresh build of each kind (#730). A version bump left the old version's units beside the new ones, 19.9% over a fresh build, where the prune leaves 2.2%.

`--census` runs `sharp/bin/census`. It reads the register of PHP# marks in `Zend/zend_compile.h` and fails on each line in `Zend/` and `ext/opcache/` that writes or compares a marked field of a marked opcode or AST kind without naming the mark, as the header of `sharp/bin/census` describes. A new mark goes in the register, beside the upstream flags of the same field and kind, with a `ZEND_STATIC_ASSERT` that fails the build when they overlap.

`--linux` runs either command inside the Debian trixie image from `sharp/docker/`, for example `sharp/bin/build --linux` and `sharp/bin/test --linux`. In a git worktree, `sharp/docker/run` also mounts the main checkout's `.git` folder at its own path, because the worktree's `.git` file names a folder inside it, so git, `sharp/bin/spec` and `sharp build` find the repository in the container as they do in the main checkout.

`sharp/bin/check` runs the checks a pull request's required jobs run, on this machine: every gate, as every CI run runs every job. A gate CI runs in the `sharp/docker/` image runs there, and a gate CI runs on the runner itself runs on this machine, so each check meets the platform it meets in CI:

- `seconds`, `CHANGES`'s check that `sharp/baseline/seconds` names no test the tree lacks
- `workflows`, `WORKFLOWS`'s checks of the workflows
- `spec-guard`, `SPEC_GUARD` with the merge base's `sharp/bin/spec`, and `COMPLETES` when `BODY` holds the pull request's body
- `build-release`, `BUILD_RELEASE`, the release `sharp` and `mago` with the standard library's code, which `mago-checks`, `plain-php` and `speed` run
- `mago-checks`, `MAGO_CHECKS`, which needs `typos` and `cargo-deny` 0.20.2 on the `PATH`, and analyzes with the release `mago` `build-release` builds
- `linux`, `LINUX` and `SPEC`, with the self-test of `sharp/bin/spec` that `UPSTREAM_AND_HOSTS` runs
- `upstream`, the upstream tests of `UPSTREAM_AND_HOSTS`
- `generated`, the checks of generated files `BUILD_LINUX` runs
- `mago-tests`, `MAGO`
- `plain-php`, `PLAIN_PHP`, on the release `sharp` `build-release` builds
- `speed`, `SPEED`, on the same release `sharp`, which counts each law's Lean heartbeats and a one-file edit's instructions against what `SPEED` counted in the newest green push run of a commit `master` holds, its `speed` artifact, and needs valgrind on Linux

`sharp/bin/check <gate>...` runs only those, and CI's jobs run `seconds`, `workflows`, `build-release`, `mago-checks`, `generated`, `plain-php` and `speed` through it, since no other script holds them. It ends with each gate's time and result.

`sharp/bin/build` configures with `--enable-werror`, as php-src's own CI does, and so does the engine the runtime image in `sharp/docker/runtime/` ships, which `.github/workflows/sharp.yml`'s `BUILD_MAGO_ENGINE` builds at `-O2` on x86_64 and arm64 for every staging run, and `.github/workflows/image.yml` installs as built, so a compiler warning fails the build that brings it in. A server runs the image, so no deploy compiles the engine with another compiler.

`sharp/bin/build` builds from nothing when the build folder was configured with other flags, such as an engine without thread safety, since php-src's Makefile tracks no header. It reruns `buildconf` and `configure` by itself when `configure.ac`, a `*.m4` file, a `Makefile.frag`, `build/Makefile.global`, `sharp/docker/Dockerfile`, `sharp/bin/build` or `Zend/zend_modules.h` changes. `configure` reads `ZEND_MODULE_API_NO` from `Zend/zend_modules.h` into the extension directory.

Run one build per tree at a time. Parallel Agents each work in their own git worktree.

## Upstream baseline

`sharp/bin/test --linux --upstream` compares the run without opcache with `sharp/baseline/linux`, and fails on any difference. It lists every test that did not pass on the untouched, thread-safe `php-8.5.12` build, as `STATUS<TAB>path`. An upstream FAIL, BORK or LEAK fails the run before any comparison, so the baseline only ever holds skips and expected failures. A changed result is a regression until the language owner accepts it by committing the regenerated file. The failing run prints the `cp` command that does this.

## Spec examples

`--spec` runs `sharp/bin/spec --self-test`, which checks one example for each of the checker's own rules in `sharp/spec-self-test.md`, then `sharp/bin/spec`. It compiles every checked code block in `docs/spec.md` and `README.md` with the `sharp` built from `sharp/mago/`, runs the lines that claim a value or a throw on the engine, and compares each annotated line with its annotation. An HTML comment above a block, such as `<!-- example map-reads: statements alone -->`, names the example and says how to build it, as [docs/architecture/spec-examples.md](../docs/architecture/spec-examples.md) describes. Every example compiles against the classes and plain PHP stubs in `sharp/harness/`. A law example (section 28) needs Lean. sharp runs the Lean version it pins from its own cache folder, `sharp/build/cache` there, or as elan's toolchain in `sharp/build/elan`, where `sharp/bin/test --mago` installs it, and else downloads it into its cache folder the first time a law compiles.

A `compile error` line needs the error its rule gives: a "not supported yet" refusal, a missing class the line doesn't name itself, or an unreadable line never satisfies it, and an error moves to it from another line only when it is one of the whole-construct errors in `MOVES` and its line's brackets enclose it. A value or `throws` annotation that no run reaches fails the check, unless a hidden `<!-- run <id> -->` comment after the example's last block holds a run line that makes the same claim.

`sharp/baseline/spec/` lists every example that fails today, one empty file `<section>/<id>` each, so pull requests that fix different examples never conflict. Its count is how far PHP# is from v1. Git tracks files, not folders, so once no example fails, a checkout has no `sharp/baseline/spec/` at all. A missing folder means no example fails: `sharp/bin/spec` reads it as an empty list, in the working tree and, with `--base`, at the base commit. The run fails when an unlisted example fails or a listed one passes, and prints the `git rm`, `mkdir -p` and `touch` commands that make the folder match. The list records which examples fail, not how, so a listed example may change its errors.

On a pull request, the `SPEC_GUARD` job runs the base commit's `sharp/bin/spec --base <commit>`, from `.github/workflows/completes.yml` on `pull_request`, so a pull request's own checker never judges it. The workflow runs on `pull_request`, as every other required check does: it needs no secret, GitHub's policy for public repositories blocks the trigger that runs the base branch's copy, and a pull request that changes the workflow lands only with `REVIEW`, the reading of its whole diff (#1521). A feature pull request changes the spec, its examples and `sharp/baseline/spec` together with its code. `GUARDED` in `sharp/bin/spec` names what measures the examples, `sharp/bin/spec` itself, and a pull request that changes any other file leaves it exactly as the base has it. Markdown never runs, so a Markdown file may change beside it. A pull request that adds or changes a file in `sharp/harness/` lists it in its body, and its review checks that no stub makes an example pass falsely. The guard lists changed files with `--no-renames`, so a renamed guarded file shows its old path, and it fails on a symbolic link at a file it reads or guards, naming the path only. The fingerprint covers the whole example but its id: its section, and every block's marker line, setup, fence language, code and run comment. An example the base has with the same fingerprint, under its id or another, never joins the list, except that a renamed example takes over its old id's entry. An `ignore` on code the base checked counts as an entry.

## Runtime images

PHP# ships its engine only as one runtime image: php-http, PHP#'s own server, on the thread-safe engine, `ghcr.io/heyjordanparker/php-sharp:<version>`, and as `:<major>.<minor>`, such as `:0.6`, which each release of that minor moves to its own image, so an app on `:0.6` gets every fix of 0.6. A release's other assets are `sharp` archives, Mago's source and their SHA-256s, with no `php` build. A server that can't run the image builds the engine from source, with the [Linux dependencies](#linux-dependencies).

`php --ri sharp` shows that a `php` is the PHP# engine. It prints the engine's version, and plain PHP prints `Extension 'sharp' not present.` and exits with status 1:

```text
$ docker run --rm ghcr.io/heyjordanparker/php-sharp:0.6 php --ri sharp
sharp

Version => <version>

Directive => Local Value => Master Value
sharp.compile_command => no value => no value
```

`sharp.compile_command` is the engine's one setting. It stays empty in production, and [Development](#development) says what it does in a dev container.

`ghcr.io/heyjordanparker/php-sharp:<version>-dev` is the same image with the Lean version that release's `sharp` proves laws with already installed, so a `sharp build` with laws in a container built from it downloads nothing, and with the sampling profiler `excimer`, which a framework app's development image installs. Both images set `XDG_CACHE_HOME` to `/var/cache`, so Mago's cache folder is `/var/cache/mago` for every user, and every user can read and write it, so a container run with `--user` finds the Lean too. The first compile with laws still builds the law checker's library there, in a few seconds. Lean takes about 3 GB, so build a dev container or a CI job on `<version>-dev` and a production image on `<version>`.

A project's own image reuses that Lean by starting `FROM ghcr.io/heyjordanparker/php-sharp:<version>-dev`, or, on the runtime image, by copying Mago's cache folder from the `-dev` image:

```dockerfile
FROM ghcr.io/heyjordanparker/php-sharp:<version>
COPY --from=ghcr.io/heyjordanparker/php-sharp:<version>-dev /var/cache/mago /var/cache/mago
```

`sharp/docker/runtime/runtime.Dockerfile` builds the engine with docker-library's `8.5/trixie/zts` recipe, from this repository's source instead of the php.net tarball, with `ext/sharp` built in, then copies `php-http`, PHP#'s server in `sapi/http`, which a CI job builds in release against that engine and which the release's archive ships as built, into `/usr/local/libexec/sharp`. It keeps docker-library's layout, so `docker-php-ext-*` and `install-php-extensions` work unchanged. The `docker-php-*` scripts are verbatim copies, and `zts/docker-php-entrypoint` is docker-library's `zts` variant's. `install-php-extensions` 2.13.2 is pinned. The PECL extensions' sources are fetched by their releases' commits, and the `install-php-extensions` script and the PEAR installer are checked against their SHA-256s, all in the tools image, so the image build downloads none of them from github.com. Compare the Dockerfile, the shared scripts and `zts/docker-php-entrypoint` with docker-library's `8.5/trixie/zts` on every merge from it. The image holds no app and names no front controller: it exposes port 8080 and stops on `SIGTERM`, and the app's image names what php-http runs.

The build context is the checkout, which CI builds from at the run's commit. The repository's `.dockerignore` leaves out the checkout's build output. The tools image `sharp/docker/tools/Dockerfile` builds, the one place each is pinned, gives the image its PHP-Parser, the `-dev` image's Lean, and every source and script the build reads, so a build tags it `php-sharp-tools` first:

```sh
docker build -t php-sharp-tools sharp/docker/tools
docker build -f sharp/docker/runtime/runtime.Dockerfile -t php-sharp .
```

A server whose PHP comes from its distribution, such as Ubuntu's packages, can't load PHP#'s extensions there: PHP# reports module API `20261009`, and every distribution extension is built for PHP's own. There PHP runs in the image, and php-http serves the app. docker-library's [documentation](https://github.com/docker-library/docs/blob/master/php/README.md) applies to the image's PHP unchanged. What follows is what a production app on PHP# gets wrong without being told.

### Extensions

The image ships the extensions its release's `php -m` lists:

```text
$ docker run --rm ghcr.io/heyjordanparker/php-sharp:0.6 php -m
[PHP Modules]
bcmath
calendar
Core
ctype
curl
date
dom
exif
fileinfo
filter
ftp
hash
iconv
intl
json
lexbor
libxml
mbstring
mysqlnd
openssl
pcntl
pcre
PDO
pdo_mysql
pdo_pgsql
pdo_sqlite
Phar
posix
random
readline
Reflection
session
sharp
shmop
SimpleXML
sockets
sodium
SPL
sqlite3
standard
sysvmsg
sysvsem
sysvshm
tokenizer
uri
xml
xmlreader
xmlwriter
Zend OPcache
zip
zlib

[Zend Modules]
Zend OPcache
```

Beside the extensions PHP builds by default, the image holds the ones an app's image would otherwise build again on every release:

- every extension of PHP's own source that links no outside library: `bcmath`, `calendar`, `exif`, `ftp`, `pcntl`, `shmop`, `sockets`, `sysvmsg`, `sysvsem` and `sysvshm`, with `intl` and `zip`, which the standard library runs on
- the database drivers `pdo_mysql`, `pdo_pgsql` and `pgsql`
- `gd`, `imagick`, and `redis` with `igbinary` as its serializer, which Laravel Sail's and serversideup's images ship

php-http loads `gd`, `igbinary`, `imagick`, `pgsql` and `redis` only when the app uses them, so an app that uses none starts with their libraries unloaded. `vendor/bin/sharp build` lists the ones an app uses in `.sharp/generations/<n>/extensions.json`: each one whose function, class, constant or name appears in a file of the project or of a package in `vendor/`, in code or in a string, and each `ext-<name>` that `composer.json` or `composer.lock` requires. php-http loads that list at startup, each extension after the ones it requires, and loads all five when a build wrote no list. The image's `php` command loads none of the five: its `php -m` lists them once a line `extension=gd.so` is in an ini file.

The app's image installs every other extension it needs with [`install-php-extensions`](https://github.com/mlocati/docker-php-extension-installer), which the image ships, such as `xsl`, `gettext`, `ffi`, or a development extension such as `xdebug` or `pcov`. The `-dev` image also holds `excimer`. A line that installs an extension the image holds builds nothing: `install-php-extensions` says "Module already installed" for it.

### The app's image

The app builds its own image on the release, with its extensions, the production `php.ini`, its own ini settings, and its compiled project in `/app`. Its `CMD` names its front controller, the `.sharp` class whose `main()` runs each request:

```dockerfile
FROM ghcr.io/heyjordanparker/php-sharp:0.6
RUN install-php-extensions xsl
RUN cp "$PHP_INI_DIR/php.ini-production" "$PHP_INI_DIR/php.ini"
COPY app.ini "$PHP_INI_DIR/conf.d/"
COPY . /app
CMD ["/usr/local/libexec/sharp/php-http", "/app/public/Front.sharp", "--listen", "0.0.0.0:8080"]
```

The project is copied after `vendor/bin/sharp build` ran in it, since the engine runs only the `.sharp/…c` units that command writes, never a `.sharp` source, and php-http refuses to start without the `.sharp/autoload.php` it writes. The image loads no `php.ini`, so until the app copies `php.ini-production`, PHP runs with `display_errors` on. `php.ini-production` still leaves `expose_php` on and `memory_limit` at `128M`, so `app.ini` sets them:

```ini
expose_php = Off
memory_limit = 256M
```

### php-http, the workers and the scheduler

php-http serves plain HTTP on port 8080. It loads the app once, runs the front controller's `main()` for each request, and serves a file beside the front controller whose type it knows as itself. php-http serves HTTPS from `[server.certificate]`, and HTTP/2 to each client that offers it over TLS; HTTP/3 and compression come from a proxy or a load balancer in front of it.

A front controller keeps each visitor's values in `Sharp.Net.Sessions`, and signs a user in with `Sharp.Net.Authentication`: the cookies `.Sharp.Session` and `.Sharp.Auth` hold their values encrypted under `SHARP_KEYS`, so the app's runtime sets it. `Sharp.Net.Authorization` answers what that user may do: a route group's filter method calls `requires` with a policy the app writes as a function, which may read data, and a request with no user gets 401 and one the policy refuses gets 403.

A route's struct, `new Routes(context).get(Paths.user, this.create)` with `Paths.user` the app's `new RoutePath<CreateUser>("/users/{email}")`, reads its values from the pattern's `{name}` segments, then the URL's query, then the body's fields, a form's or an `application/json` object's, and the first source that holds a name wins. A request whose values the struct can't read gets a 400 `application/problem+json` body, RFC 9457, whose `errors` names each invalid field and its problems, before the handler runs. The same `RoutePath` builds a link to the route: `Paths.user.path(new CreateUser("a b@c", 7))` is `/users/a%20b%40c?age=7`, so a redirect or a form never writes the route's path by hand.

php-http, the queue worker and the scheduler each run as their own container of the app's image, here `app-php`:

```sh
docker run -d --name app --restart always --user "$(id -u web):$(id -g web)" --network host app-php
docker run -d --name worker --restart always --user "$(id -u web):$(id -g web)" --network host --memory 512m \
  -w /app app-php php artisan queue:work
docker run -d --name scheduler --restart always --user "$(id -u web):$(id -g web)" --network host --memory 256m \
  -w /app app-php php artisan schedule:work
```

`--user` runs php-http and the workers as the deploy user, here `web`. `--network host` gives each container the host's `127.0.0.1`, where the app reaches a Redis or a database that listens only there.

### Deploying a release

Each release is a new build of the app's image. Its build stage compiles the project and keeps only what the runtime reads, and its runtime image copies that, so the server never compiles and never holds the compiler:

```dockerfile
FROM ghcr.io/heyjordanparker/php-sharp:0.13-dev AS build
COPY --from=composer:2 /usr/bin/composer /usr/bin/composer
WORKDIR /app
COPY . .
RUN composer install && vendor/bin/sharp publish && composer install --no-dev --classmap-authoritative

FROM ghcr.io/heyjordanparker/php-sharp:0.13
COPY --from=build /app /app
```

The containers then restart on it:

```sh
docker build -t app-php .
docker stop app worker scheduler
docker rm app worker scheduler
```

Then the `docker run` lines above start them on the new image.

`vendor/bin/sharp publish` compiles as `vendor/bin/sharp build` does, and when every file is accepted it leaves `.sharp/` holding `autoload.php`, `classes.php`, `exports.php`, the newest generation's ref and one pack with the objects that generation reaches. When a file is refused it prints the refusals, exits 1 and deletes nothing.

`composer install --no-dev` installs no `require-dev` package, so `heyjordanparker/mago-sharp` goes in the app's `require-dev`: the build stage installs it, and `--no-dev` drops it after `publish`.

`docker stop` sends php-http `SIGTERM`: it takes no new connection, lets each request in flight finish within 30 seconds, then exits 0. A proxy in front holds or retries the requests that arrive while the container restarts.

A worker or scheduler container resolves `-w /srv/www/app/current` once, when it starts, so it keeps running the release it started in. `docker restart` starts each in the new release, and Laravel's worker with `pcntl` stops between jobs on its signal.

### Development

An edit to a `.sharp` file, or to a plain PHP file whose signature a unit read, such as a base model's, makes the unit out of date, and the engine refuses it until the next `sharp build`. A dev container compiles it when it loads instead, with this line in its `php.ini`, or in a file in `conf.d`:

```ini
sharp.compile_command = "vendor/bin/sharp --no-version-check --no-extensions build"
```

- **The engine runs the command at most once per request,** when a `.sharp` file it loads isn't compiled or is out of date, then loads what it wrote. FrankenPHP, its worker mode and `php` on the command line all run it.
- **It runs in the project root,** the nearest folder above the file that holds `.sharp/`. A project with no `.sharp/` folder has no root, so its first compile is by hand.
- **`vendor/bin/sharp` is the Composer wrapper,** and it runs on the engine's own `php`. The binary it wraps sits under a folder named for its version and platform, so no line names it.
- **`--no-extensions` keeps the extension hosts out of the compile a request waits for.** Their rules run in `sharp build` and in CI, and the deploy's `sharp build` checks every one.
- **`sharp build` of the whole project writes the `.sharp` folder too,** as `sharp build` writes it, before its hosts run, from the same analysis and lowering as the hosts' folder. A save needs `sharp build` alone.
- **A compile never starts another.** The command runs with `SHARP_COMPILING=1`, and so does every process `sharp` starts, such as an extension host's `php`. A process that has it set never runs the command, and gets the refusal. Without it, an extension host that loaded a file the checker refused would compile again, and that compile's hosts again, until `fork` failed.
- **The user that runs PHP must be able to write the project's `.sharp/` folder.** A command that fails adds how it ended and its last three lines of stderr to the refusal, as "… failed with exit 2: … ERROR can't write the file `…/.sharp/app/Orders/Order.sharpc`: Permission denied (os error 13)" for a project the user can't write.
- **A project compiles once at a time.** A request holds the lock of `.sharp/compile.lock` while it runs the command, in one container or in several on one host's mount, as FrankenPHP, the queue worker and the scheduler are. A request that finds a file stale while a compile runs waits for that compile, checks its file again, and runs the command only when the file is still stale. `sharp build` writes each file beside the old one and renames it over it, so a request reads the old file or the new one, never part of one.
- **A failed compile fails again at once until an input changes.** `sharp build` keeps the record of a compile that refused a file, with what it printed, so the next compile with every input as it was prints the same errors and exits 1 without compiling. Each request that waited for a failed compile gets its refusal that way. A compile whose law checker refused a file keeps no record, so the next one runs the checker again.
- **The compile ends with the request that started it.** The command runs in a process group of its own, and once it exits, the engine kills every process it left running. A request killed mid-compile, and on Linux one that times out or whose thread FrankenPHP stops, leave the group to a watcher process in it, which sends it SIGTERM, which `sharp` passes on to the processes it started, and SIGKILL a second later.
- **With opcache's default `opcache.validate_timestamps=1`,** FrankenPHP checks a file it cached every `opcache.revalidate_freq` seconds, 2 by default. A request within 2 seconds of an edit runs the bytecode it cached, with no compile.
- **FrankenPHP's worker mode sees an edit only after the worker restarts,** as plain PHP's worker mode does. A worker keeps the classes it loaded, reads each input of a unit once, and runs the command at most once. The first stale file it loads after a restart compiles.

A request after an edit waits for one whole `sharp build`. On a project of 79 PHP# classes and about 1,900 PHP files, the request right after an edit waits about 7 s in a container. Measured on the previous release's image, for projects with no extension host, on a Mac whose load averaged 120 on 12 cores:

| Project | Where | Request after an edit | The request after it |
| --- | --- | --- | --- |
| One PHP# class and the standard library | `php`, a folder in the container | 670 to 850 ms | 13 to 70 ms |
| 79 PHP# classes and 1,979 PHP files | `php`, an OrbStack bind mount | 7.1 s, the median of 3 | 67 ms |

The compile alone took a median of 3.8 s in that container through the mount, and 1.9 s on the Mac itself, with the same `sharp` built for macOS.

Production leaves the setting empty. A stale deploy is then refused, loudly, instead of compiled by the first request, which would wait seconds and need a release the PHP user can write. The image's build stage runs `vendor/bin/sharp publish`, so the server never compiles, as in [Deploying a release](#deploying-a-release).

## Composer

`sharp/composer/` is the Composer plugin `heyjordanparker/php-sharp-composer`. Composer's autoloader then tries `.sharp` after `.php` by the PSR-4 rules. Composer's class map scanner reads only `<?php` files, so `sharp build` writes the class map of PHP# classes, `.sharp/classes.php`, from what it compiled: every class each file runs as, a package's included, and each class of the standard library. It writes each `[Export]` function into `.sharp/exports.php`. The package's `autoload.php` finds each project by the root package Composer's `installed.php` records, requires its `exports.php` as it loads, and reads its `classes.php` at the first class lookup, so a class loads under `--classmap-authoritative` too. The package's autoloader includes every `.sharp` class itself, never Composer's, so on plain PHP the first one stops with "This project needs the PHP# engine" before its source can reach the output. A test file a runner includes itself stops at the plugin's test bootstrap, `require-engine.php`, as [Running tests](#running-tests) describes. The engine comes from the [runtime images](#runtime-images). PHP code that lists a folder's `*.php` files finds no PHP# class, so an app names each PHP# console command, controller and listener through its framework's explicit registration (decision 81).

`sharp/composer/library/Sharp/Internal/Builtins.sharp` gives each PHP built-in function its effect, as `extern global.fopen uses Files;`. Only a standard library file names a built-in through `global`: in a project's code, `global` is an ordinary name (spec section 23), and a built-in is reached only through the standard library (spec section 8). `sharp/bin/builtins` writes it from PHPStan's php-8-stubs, at the version and SHA-256 it pins, for every PHP 8.5 function in PHP's root namespace that Mago's prelude in `sharp/mago/crates/prelude/` declares. `RULES` in the script maps each function to its effects, or to none, by its extension and name, and the run fails on a function no rule covers. Each line ends in `uses`, and a function no effect reaches says `uses none`. The file also declares pure each PHP 8.5 exception class the prelude declares, as `extern ValueError uses none;`: `Exception`, `Error` and every class whose parents reach one of them. `sharp/bin/builtins --self-test` checks that each rule gives the effect of its row in `ROWS`, and that removing the rule changes that row. The Linux job runs both and fails when the file differs from the committed one.

`sharp/composer/` is the plugin's source of truth. Composer installs it from `heyJordanParker/php-sharp-composer`, a read-only split that CI rewrites from this folder's history, the way Symfony splits its components. Change the plugin here, never in the split.

## Running tests

An app's tests run on the PHP# engine under PHPUnit or Pest, through the same loading as the app:

```sh
vendor/bin/sharp build         # first, after every change to a .sharp file
vendor/bin/phpunit
vendor/bin/pest --parallel      # or vendor/bin/pest
```

A test run loads a PHP# class the way the app does. The test runner includes a test file it lists itself, and the plugin's loader includes any other `.sharp` file by the PSR-4 rules. Either way, the engine runs the compiled unit, `.sharp/<path of the source>c` under the project root, and never the source. So `sharp build` runs before the tests. A test that loads a class whose unit is missing or out of date fails with the refusal, such as `app/Mail/SmtpMailer.sharp is out of date (app/Mail/SmtpMailer.sharp changed). Run vendor/bin/sharp build.`

A test runner includes each `.sharp` test file it lists itself, past the plugin's loader, and plain PHP prints a `.sharp` file's source as output: Pest then reports "No tests found" and exits 0. So `phpunit.xml` names the plugin's bootstrap, `<phpunit bootstrap="vendor/heyjordanparker/php-sharp-composer/require-engine.php">`, in place of `vendor/autoload.php`. PHPUnit, Pest and ParaTest load it before any test file, in each child process too. It loads `vendor/autoload.php` when the runner hasn't, and on plain PHP it stops the run with "This project needs the PHP# engine" before any test file is read.

**PHPUnit** finds a PHP# test class when `phpunit.xml` lists its files, as `<directory suffix="Test.sharp">tests</directory>` beside `<directory suffix="Test.php">tests</directory>`. A test file's test module applies while each of its tests runs (spec section 32), in PHPUnit's process, in the child process of `#[RunInSeparateProcess]` and under `--process-isolation`. `sharp/phpunit/` is such a project, and `sharp/bin/test --phpunit` runs it.

**Pest** runs on PHPUnit, with the same `phpunit.xml`. A Pest test file is plain PHP, so its `test()` and `it()` calls use PHP# classes as any PHP code does, and it declares no test module. Pest also runs a PHP# test class that `phpunit.xml` lists, and that class's test module applies.

**Parallel Pest** runs each worker as its own PHP process, started with the `php` that runs Pest, so start Pest with the engine. Every worker reads the same `.sharp/` folder, which the one `sharp build` before the run wrote. In the CLI, opcache's shared memory belongs to one process, so the workers share bytecode only through `opcache.file_cache`, when `php.ini` sets it with `opcache.enable_cli=1`. The engine caches a `.sharp` file under the revision of its compiled unit, not under the source's modification time. With `opcache.validate_timestamps=1`, the default, workers that share a file cache need nothing beyond the one compile before the run:

- after a source edit with no compile, every worker refuses the out-of-date unit, as without opcache
- after the compile, each worker reads the new unit, and the file cache replaces the entry of each file whose unit changed
- a worker writes an entry only when no other worker has written it, under an exclusive lock, and reads one under a shared lock, as upstream opcache does

The file cache outlives each run, and `opcache.validate_timestamps=0` skips the check. Then every worker runs the bytecode an earlier run cached, of `.sharp` and `.php` files alike, and a suite can pass against code that no longer exists. So keep `opcache.validate_timestamps=1` wherever tests run with `opcache.file_cache`, or empty the file cache folder after each `sharp build`.

**`sharp format` writes each missing `extern` line.** PHP# code that reaches a plain PHP class no `extern` line declares is refused with "`NullLogger` has no `extern` line." `sharp format` writes the line, `extern NullLogger uses any;`, with the `import` it needs, into `Stubs/Externs.sharp` in the first PSR-4 folder of `composer.json`'s `autoload`, under that folder's `Stubs` namespace, as `sharp convert` does. It creates the file and its folder when they are missing, and keeps every line the file holds. A project whose `composer.json` maps no PSR-4 folder gets no file. Name the line's effects in place of `any` when you know them, and a test run names them for you.

**A test run checks the `extern` lines.** An `extern` line's `uses` is a claim about plain PHP that `sharp build` can't check. Start the tests with `sharp.effect_report` set to a file, and each call of a plain PHP method an `extern` line declares records each built-in it runs, then `sharp debug effects` reads the file:

```sh
vendor/bin/sharp build
rm -f build/effects.json
php -d sharp.effect_report=build/effects.json vendor/bin/phpunit
vendor/bin/sharp effects build/effects.json
```

A built-in has the effect the standard library's `extern` line of it gives, as `PDO` has `Database`. A line whose calls ran an effect it doesn't list is an error, and `sharp debug effects` exits non-zero on one: "`Validator.check` is declared `uses none` (app/Stubs/Libraries.sharp:4), but it ran PDO::query, which has the effect Database." A `uses any` line gets the `uses` its calls needed: "`Formatter.format` is declared `uses any`, and used nothing in 14 calls: declare it `uses none`." A built-in counts against the innermost declared call that runs it, and nothing counts while PHP# code it calls back runs, while a class loads, or when the built-in names a file inside the method's own package by its first argument. Each request appends one line to the file, so delete it before a run. A relative path is read from the folder PHP starts in. Without the setting, the engine observes no call.

**A tool reads a file's outline.** `vendor/bin/sharp outline app/Shop/Cart.sharp` prints the file's symbols as an indented tree, each with its kind, name and `line:character`, then its parse errors, and `--json` prints one JSON object per file named, in the order given. `--stdin-input` outlines the bytes on its standard input, which an editor's unsaved buffer gives, with the one path given labelling them and choosing the language: PHP#'s for a `.sharp` file and PHP's for any other, as `sharp build --stdin-input` takes them. Each object holds the file's `namespace`, its `symbols` in the Language Server Protocol's `DocumentSymbol` shape, each with its `range`, `selectionRange`, `detail` signature, effective visibility, supertypes, attributes and members as its `children`, each function, method and constructor with its cyclomatic complexity and its `returnType`, and each property, field and constant with its `type`: the type a member call on the value resolves against, by its full name, and `null` for a built-in type, as `List` and `string` are. Then come its `imports`, and its `references`: each `new`, `typeof` and `::class`, with the full name its file's namespace and imports resolve it to, and each call, with the declaration it runs as its `target` and the type it names that declaration on as its `receiverType`, as the last `sharp build` resolved them, and with `receiverCall`, the index of the call whose result it is made on, so `post` in `Client.make().post()` names `make`. Outline reads those from the analysis the last compile saved, as a code index is read, and compiles nothing: a file that changed since that compile, a file the compile didn't analyze, and a call that runs no one declaration have a `null` `target` and `receiverType`. Positions are the protocol's: 0-based lines, and characters in UTF-16 code units. A file with syntax errors prints what the parser recovered, with each error under `errors`, and exits 0. It exits non-zero, with the reason on its standard error, only for a file it can't read. Its `version` is 1, and it rises with any change to the shape, which only gains fields within a version.

## macOS dependencies

```sh
brew install autoconf bison curl re2c pkgconf icu4c libiconv libpq libsodium libzip oniguruma
```

## Linux dependencies

A source build on Debian or Ubuntu needs these packages:

```sh
apt-get install --no-install-recommends autoconf bison ca-certificates dpkg-dev file g++ gcc git libc-dev \
  libcurl4-openssl-dev libicu-dev libedit-dev libonig-dev libpq-dev libsodium-dev libsqlite3-dev libssl-dev libxml2-dev \
  libzip-dev make pkg-config re2c rustup zlib1g-dev
```

On a fresh Debian trixie or Ubuntu 24.04 with only these, `./buildconf --force`, then `./configure $(sharp/docker/runtime/configure-options)`, the options the image's engine configures with, and `make`, build `sapi/cli/php` and the embed SAPI's `libphp` php-http links, and `php --ri sharp` prints the tree's version. `rustup` downloads the Rust toolchain the repository's `rust-toolchain.toml` names at the first build. Every engine builds `intl`, since the standard library's `string.normalized()` runs on it, `bcmath`, since its `Decimal` and `BigInteger` run on it, and `zip`, since its `ZipArchive` runs on it. `--with-pdo-pgsql` links PostgreSQL's client library, which `libpq-dev` installs.

## CI

Every macOS job in `.github/workflows/sharp.yml` and `.github/workflows/release.yml` runs on the runner the repository variable `MAC_RUNNER` names, GitHub's `macos-15` while it is unset. The variable is `self-hosted`, which is the one registered runner `php-sharp-mac`, one job at a time. That runner runs in macOS virtual machines on the build host, so the job's file events come from a kernel no other work on the build host writes to (#1042). `sharp/bin/mac-runner image` builds one machine, `php-sharp-runner-image`, from Cirrus Labs' vanilla macOS 26 image, registers its runner, and builds a rebuild beside it under another name, which takes its name once its last step passes, so no job stops for a rebuild. A launchd job runs `sharp/bin/mac-runner serve`, which clones that machine for each job, runs the clone until its runner's `run.sh --once` has taken one job and the clone has shut itself down, then deletes the clone, so no job's writes outlive it (#1681). A staging run has one Mac job, `MAC_TESTS`, which a pull request's run skips: it builds the debug engine, and `sharp` with every test binary of `sharp/mago/` in the dev profile, linked with that engine, and runs every test the Linux jobs run: the PHP# suite and Mago's workspace tests in one `sharp/bin/test`, the whole-project proof of `sharp convert` among them, then `plain-php`. Two Linux checks can't run on macOS: the JIT, since Apple silicon has no thread-safe JIT, as `ext/opcache/config.m4` warns, and the upstream tests, whose `sharp/baseline/linux` holds Linux's results. The release's macOS `sharp` builds in `release.yml`'s `build` matrix, in its `aarch64-apple-darwin` entry. A job on the runner installs nothing outside its workspace and the runner's own `RUSTUP_HOME`, `CARGO_HOME` and `HOME`, so it uses Homebrew's PHP, Composer and build formulae as installed. Each job starts in a fresh clone, so it builds from its tree with no file an earlier job left. `MAC_TESTS` sets sharp's cache folder to the checkout's `sharp/build/cache`, as `sharp/docker/run` does on Linux, so the law checker builds its Lean library in the job's checkout, not in the runner's home. Jobs run `.github/actions/usage` after their checkout and as their last step, which writes a notice titled `usage` with the CPU-seconds and the peak memory the job used, so every run measures itself.

`.github/workflows/sharp.yml` builds and tests on Linux in the `sharp/docker/` image, and on macOS in a staging run, for every push to a pull request into `master` and every push to `staging`, whatever it changed. A push to `master` starts no run, since its commit is one a staging run already tested. Each pull request's run is in a concurrency group of its own, where a newer push to the pull request cancels its run in progress, so no push to one pull request cancels another's run. Each staging push's run is in a group of its own too. A pull request's run runs every job to its end, so one run reports every failure. In a staging run a job that fails runs `.github/actions/cancel-failed-run` as its last check, which cancels the run, since it can no longer land, so `queue.yml`'s next batch and the Mac take its place. A pull request's run runs the Linux suites in slices on GitHub's 4-core runners, and GitHub runs 20 of the account's hosted jobs at once, across all its repositories. `LINUX (1/2)` and `(2/2)` each run a slice of the PHP# suite with `sharp/bin/test --shard` on the thread-safe engine php-http runs, without opcache, in shared memory twice per process, and under the tracing JIT, balanced by the seconds of `sharp/baseline/seconds`, so the slice that weighs least also runs the whole-project proof of `sharp convert`. A hosted runner can be 1.9 times slower than another on the same slice. The last slice also runs `--census --differential --phpunit`, so a PHP# test class runs under real PHPUnit on every change. `SPEC (1/2)` and `(2/2)` each check half of the code examples in `docs/spec.md` and `README.md` with `sharp/bin/spec --shard`. `UPSTREAM_AND_HOSTS` runs the upstream tests without opcache and `sharp/bin/spec --self-test`. `SPEED` runs `sharp/bin/check speed` in the `sharp/docker/` image, on the release `sharp` that `BUILD_RELEASE` built in the same run, which it downloads as `PLAIN_PHP` does, so it builds nothing. It compares with what `SPEED` counted in the newest green push run of a commit `master` holds, its `speed` artifact, which `sharp/bin/check --speed-baseline` downloads. It fails when a law of that baseline counts more than 6 Lean heartbeats above its own or ends unproven where the baseline proved it, when the law corpus counts more than 1.0001 times its heartbeats, or when a one-file edit of the c2ks project retires more than 1.001 times its instructions, each bar twice the largest move measured between commits that changed no Rust, C, header or Lean file. Valgrind's cachegrind counts the edit's instructions on one thread, since a hosted runner exposes no hardware counter. `LAND` moves `master` only to a staging commit whose run passed, so a commit that proves or compiles slower never reaches `master`. The suites all run on one build: `BUILD_LINUX` builds and installs the engine in the `sharp/docker/` image, and `sharp` with every test binary, from nothing, and keeps the engine's CLI and install and `sharp` as an artifact, which each suite unpacks and runs with `sharp/bin/test --no-build`. It also runs `sharp/bin/check generated`, the checks of generated files.

No pull request's run builds the release, and none runs `MAC_TESTS` or `IMAGE`, which run only in a staging run, on the tree that lands. Every run builds and tests everything from source, with no cache and no result of an earlier run (#721), so a run's length is what building and testing PHP# costs. A red staging run opens an issue, or comments on the one still open, and `master` stays where it was. `MAC_TESTS`'s dev build keeps the debug assertions and overflow checks the release profile turns off, and its `plain-php` runs on that build, which `release.yml`'s Mac build runs again on the release binary. No job runs the suite on arm64 Linux: `IMAGE`'s arm64 image shows that its engine starts and lists the `sharp` extension. `ASAN` runs alone, nightly on `master`'s tip, or on the branch `gh workflow run sharp.yml --ref <branch>` names: it builds the engine in the `sharp/docker/` image, as every Linux suite does, with AddressSanitizer, through the `CFLAGS` and `LDFLAGS` php-src's own CI sets, and runs `sharp/bin/test` with the environment `run-tests.php --asan` sets, so a memory error of the engine fails a test, and a failed run opens its own issue.

`.github/workflows/image.yml` builds the runtime image at `-O2` with `--enable-werror`, on an amd64 runner and on an arm64 one, from nothing in each job's own BuildKit builder. No job downloads a pinned file from github.com: the tools image, `sharp/docker/tools/Dockerfile`, holds the PHP-Parser `build/gen_stub.php` pins and the Lean `lean-toolchain` pins, unpacked from the release archive at the SHA-256 `sharp/mago/crates/sharp-lean/src/library.rs` pins, in `/opt`, and in `/runtime` the sources, `install-php-extensions` and the PEAR installer the runtime image builds from, and `base-images.yml`'s `DEVELOPMENT` job builds it for amd64 and arm64 and pushes it under its Dockerfile's blob hash. `IMAGE` copies both from it, the `-dev` image's Lean included, and builds it in the job only for a tools Dockerfile no `base-images.yml` run pushed yet. The `sharp/docker/` image copies both from it too, and so carries the pinned Lean as elan's toolchain in its `ELAN_HOME`, `/opt/elan`, where sharp finds it, so no Linux job downloads it, where the install #696 reports failed: `SPEC` and `SPEED` run in the image, `sharp/bin/test` fails on Linux when the image lacks `lean-toolchain`'s pin, and a `SPEC` job fails when sharp downloaded Lean anyway. It also carries the Rust the repository's `rust-toolchain.toml` pins in its `RUSTUP_HOME`, `/opt/rustup`, which every cargo of the engine and of `sharp/bin/build-mago` runs, so no Linux job downloads Rust either. The run's user can't write there, so a pin that moves without `sharp/docker/Dockerfile` fails the build that reads it, where rustup would install the new toolchain. Its builds and its pulls of the pushed images, and `sharp/docker/run`'s pull and build of the `sharp/docker/` image, which every Linux job runs in, go through `sharp/bin/network`, which runs a command again, up to 4 tries in all, waiting a random 0.5 to 1.5 s before the second, 4 s before the third and 7.5 s before the fourth, as Cargo's `net.retry` does, when its output shows the network failed it, so one dropped connection or a service unavailable for several seconds fails no job: a job failed run 45091043799 on an `i/o timeout` from ghcr.io. It pushes the image by digest, scans it, then runs `sharp/bin/php-extensions` from the pushed image's `php` on every extension the image ships beside PHP's defaults, which the job's `EXTENSIONS` lists, as [Extensions](#extensions) does, and from the `-dev` image on those and the ones its `DEV_EXTENSIONS` lists, and `sharp/bin/php-extensions` holds a call for each, so an extension added to an image goes in both. The image also carries the PHP-Parser that `build/gen_stub.php` reads, at the version `gen_stub.php` pins and its SHA-256, which `sharp/bin/check generated` links into `build/`, so no run downloads it, where run 45113483078 failed when GitHub answered with no archive, and the check fails when the image lacks the pin. `BUILD_LINUX` also fails when a generated file differs from the committed one, when `ext/sharp/sharp_unit.h` differs from the header `sharp/mago/` generates from `Zend/zend_ast.h`, or when `ext/sharp/Cargo.lock` or `sharp/mago/Cargo.lock` names a local `path+file://` or `git+file://` source.

`sharp.yml`'s `BUILD_MAGO_ENGINE` builds the engine the release `sharp` links, `BUILD_RELEASE` builds the release `sharp` of each Linux platform on it, and `MAGO_CHECKS` runs Mago's own gates in `sharp/mago/`, with the toolchain `sharp/mago/Cargo.toml`'s `rust-version` names, which `release.yml` builds the binaries with. `MAGO_CHECKS` runs `sharp/bin/check mago-checks`: `typos`, `cargo deny check advisories` on both `Cargo.lock` files, which fails on any vulnerability, unsound or yanked crate and prints unmaintained ones as warnings, the PHP SDK's tests, formatting, clippy, and that the fuzz crate's `Cargo.lock` is current, then analyzes the standard library in `sharp/composer/` with the Linux `sharp` `BUILD_RELEASE` built in the `release` profile, which it downloads, and fails on any note. The workspace's tests run on the one build of Mago's dev target that `BUILD_LINUX` makes in the `sharp/docker/` image, which keeps the test binaries, `sharp` and `build-mago`'s `build.json` as an artifact: `MAGO (1/3)` to `(3/3)` run them with `sharp/bin/test --mago --no-build --shard`, a third of the tests each, balanced by their seconds. `MAC_TESTS` runs them on macOS. Both jobs run on Ubuntu 24.04, whose glibc 2.39 is older than the `sharp/docker/` image's 2.41, so `SPEED` runs its `sharp` in the image: on `ubuntu-latest`, Ubuntu 26.04, it needed glibc 2.43, and `SPEED` failed on run 45139352435. When a pull request from this repository closes, `.github/workflows/closed-pull-request.yml` cancels each of its runs that hasn't ended. A pull request from another repository gets a token that can't. `PLAIN_PHP` runs `sharp/bin/check plain-php` on Linux with the runner's own PHP, and `MAC_TESTS` runs it on macOS. It installs `heyjordanparker/php-sharp-composer` from `sharp/composer/` and `heyjordanparker/mago-sharp` from `sharp/mago/`, with the release `sharp` that `MAGO_CHECKS` built on Linux, the dev `sharp` in `MAC_TESTS`, or the release `sharp` in `release.yml`'s Mac build, then runs `sharp build` and `sharp build` on a one-class `.sharp` project. Last it installs `sharp/phpunit/` and runs its tests, which must stop with "This project needs the PHP# engine" and print none of `tests/Shop/CheckoutTest.sharp`.

A commit message line such as `Completes: §6.1, §9` claims those sections are done, so the pull request that lands the commit checks it. The `COMPLETES` job in `.github/workflows/completes.yml` runs the base commit's `sharp/bin/spec --completes` on the merge commit with the messages of the commits it holds and its base lacks, from the API's compare, on `pull_request` when the pull request is opened, edited, pushed to or reopened, as `SPEC_GUARD` does in the same workflow. It fails on a `Completes:` line in any other form, such as `**Completes:** §6`, on a section with no checked example, and on a section `sharp/baseline/spec` still lists. `§9` covers `§9.1`.

`sharp.yml`'s `WORKFLOWS` job runs `sharp/bin/check workflows`, which fails when a `uses:` in `.github/workflows` or `.github/actions` names an action that is not ours at anything but a full 40-character commit SHA, when a Dockerfile under `sharp/docker` has a `# syntax=` line, whose frontend BuildKit pulls from Docker Hub with no login, and when `actionlint` finds a problem in any workflow. `.github/actionlint.yaml` names the labels of the self-hosted Mac runners, and actionlint runs shellcheck on every workflow. The check runs in the `sharp/docker/` image, which copies actionlint at the version `sharp/docker/tools/Dockerfile` pins from the tools image, so no run downloads it.

`master` takes changes only through `sharp.yml`'s `LAND`. The ruleset `master merge gate` requires `CI_PASSED`, `SPEC_GUARD`, `COMPLETES` and `QUEUE`, a check no run reports, so GitHub never merges a pull request itself, and it lets past only the deploy key `LAND` pushes with. The ruleset `master history` refuses deletion and any push that isn't a fast-forward. `CI_PASSED` passes when each job it needs passed: `CHANGES`, `BUILD_MAGO_ENGINE`, `BUILD_LINUX`, `BUILD_LINUX_PACKAGES`, `MAGO_CHECKS`, `PLAIN_PHP`, `SPEED`, `LINUX`, `MAGO`, `UPSTREAM_AND_HOSTS`, `SPEC`, `WORKFLOWS`, `MAC_TESTS` and `IMAGE`, where only `MAC_TESTS` and `IMAGE` skip, on a pull request, and `BUILD_LINUX_PACKAGES` skips in any run whose `BUILD_LINUX` published no package, a pull request's among them: it builds the same engine and `sharp` on arm64 in the `sharp/docker/` image, and publishes the `linux-aarch64-debian13` package of each package `BUILD_LINUX` published, so a build on the build host pours them in place of compiling them (#2147). A red job in a staging run fails `CI_PASSED`, which opens the red-master issue, and `LAND` opens it itself when it fails.

Each change lands on `master` alone (#722): one issue is one branch `issue/<number>` off `master`, built in its lane's own worktree, and one pull request into `master` with auto-merge on. A pull request is ready once its auto-merge is on and its head passed the checks `master merge gate` requires. `.github/workflows/queue.yml` merges the ready pull requests onto `master`'s tip and pushes the result to `staging`, whose run runs every check on the tree that lands, and `LAND` moves `master` to its commit with a fast-forward, so `master` stays green, and a broken change fails its batch, then its own, while the changes behind it go on. The pull request starts the required runs because a builder opens it with the language owner's `gh` login, where one `GITHUB_TOKEN` opened would start none. A change to `sharp/bin/spec` reaches `master` in a pull request of its own, which `SPEC_GUARD` requires.

PHP# and Mago release together at one version, which each landing's merge commit names in its message's `Version:` trailer: `queue.yml` writes it as it merges a pull request onto `master`, the parent's version plus one patch, or the next minor at patch 0 when the pull request's title has `!` before its colon. In the tree, `sharp/mago/Cargo.toml`'s root package, `sharp`, is `0.0.0`, as every other crate of the workspace is, in every build. A release's build takes its version from `MAGO_RELEASE`, which `release.yml`'s `build` job sets, and `sharp.yml`'s `BUILD_MAGO_ENGINE` sets from the commit's trailer for the engine the runtime image ships: `sharp/mago/build.rs` builds it into `sharp`, and `ext/sharp/Makefile.frag` writes it into the engine's `sharp_version.h` as `PHP_SHARP_VERSION`. Without it, both take the root package's `0.0.0`. cargo hashes a crate's version into its symbols, so a release's symbols are its profile's wherever their code is the same (#1164). Each release's notes are the `## Changelog` sections of the pull requests merged since the newest published release, with what to change when upgrading first, which `.github/pull_request_template.md` holds, so the list of releases on GitHub is the changelog. `queue.yml` starts `.github/workflows/release.yml` on `master`'s tip once a staging run landed, when no pull request waits to land or once 2 landings since the newest public release are unreleased. It starts none for a tip a tag names, none for a tip with no trailer, whose changes ship with the next landing's release, and none when no pull request since the newest public release has a `## Changelog` entry, which `sharp/bin/release-notes` finds. The release builds its assets once. `VERSION` runs `sharp/bin/check --release`, `crate_metadata` writes the release's notes, `source_archive` writes Mago's source archives, and `build` builds `sharp` for macOS on Apple silicon and for glibc 2.39 or later Linux on arm64 and x86_64, the platforms PHP# runs on, each on a runner of its own platform, and checks it with `sharp --version`, `sharp build` and `sharp build` on a one-class `.sharp` project. Each binary builds with `cargo build --locked --release --target=<target>`. `sums` writes `mago-<version>-sha256sums.txt`, the SHA-256 of every other asset. The release run builds no image: the staging run that landed its commit built the runtime images at its version. Every artifact is kept for the repository's artifact retention, 90 days. No pull request's run builds them, since it only has to prove the tree compiles and passes its checks on its test builds: while a bump waited on `next`, every run there built the release, and run 44997846679 took 45 minutes, 16.5 of them the release build alone after its checks had ended. `RELEASE` checks each asset against its SHA-256 and fails on any mismatch. It then uploads exactly those files to a draft GitHub release that targets the run's commit. `BOOT` then tests each Linux `sharp` of the draft with its platform's staging image, and `PUBLISH` makes it public, which creates tag `v<version>` on that commit in the same call, then tags the images, and `COMPOSER` pushes both Composer tags after it. The `release` group runs one release at a time, and a run that fails before `PUBLISH` leaves a draft, which the next release run of the same commit fills. No workflow runs on a tag push, and nobody tags by hand. `install.sh`, `sharp self-update` and the Composer package `heyjordanparker/mago-sharp` download `sharp` from these releases. `install.sh` and `sharp self-update` verify the archive's SHA-256 against `mago-<version>-sha256sums.txt` before they extract it. Once the release is public, `release.yml`'s `COMPOSER` job downloads every published asset and checks it against the SHA-256s the run wrote, then pushes the tag of `heyJordanParker/mago-sharp`: the split of `sharp/mago/`, plus a commit that adds the release's SHA-256s as `composer/sha256sums.txt`, and the Composer wrapper refuses an archive whose SHA-256 differs.

`PUBLISH` also tags the runtime image as `ghcr.io/heyjordanparker/php-sharp:<version>` and `:<major>.<minor>`, which moves to each newer patch of that minor, never as `latest`, for `linux/amd64` and `linux/arm64`. The staging run that landed the release's commit built it through `image.yml`, at the version of the commit's trailer: each platform builds on its own native runner with Buildx, both at once, and pushes by digest with BuildKit's provenance and SBOM attestations, and keeps the digest and the commit it built from. `PUBLISH` downloads those digests from the newest green staging run of the release's commit, checks that commit has the release's tree, tags the two platforms' digests as one image. BuildKit, its SBOM scanner and the bases are `.github/workflows/base-images.yml`'s copies in ghcr.io, pulled after the login at the digests `image.yml` and the Dockerfiles pin, so the job makes no anonymous Docker Hub pull. CI sets the runtime Dockerfiles' `REGISTRY` to `ghcr.io/heyjordanparker`, and a local build keeps the public default at the same digest. `IMAGE` scans each platform's pushed image with Trivy on its own runner before `PUBLISH` may tag it, and fails on a critical or high CVE that a fixed package resolves. Before `PUBLISH` tags them, `release.yml`'s `BOOT` job tests each platform's staging image with that platform's release `sharp`, on a runner of its own platform: `.github/actions/boot-image` compiles the standard library and its one-class app with that `sharp`, builds the app's image `FROM` the staging digest, requests `/` on port 8080 within 30 seconds, and checks that `docker stop` ends it with exit 0. So the digests `PUBLISH` tags are the ones that loaded the extension set and served an app the release's `sharp` compiled. `base-images.yml` copies the bases every day, and when a copy has a new digest its `PIN` job pushes a branch named from the new digests, which moves the Dockerfiles' pins to them, and opens or updates one issue that names the old and new digests and links the branch's compare view. An Agent opens the pull request from that issue, so its CI runs: one that `GITHUB_TOKEN` opened would start no workflow, and letting GitHub Actions open pull requests would let every workflow's token approve them. The BuildKit pin, `image.yml`'s `BUILDKIT`, changes by hand with its version, because `GITHUB_TOKEN` can't push a change to a workflow.

In a release, once `RELEASE` and `PUBLISH` passed, `release.yml`'s `COMPOSER` job splits `sharp/composer/` with `splitsh-lite` and pushes the result to `master` of `heyJordanParker/php-sharp-composer`, and to its tag `v<version>`. It pushes with the split repository's deploy key, kept in the `PHP_SHARP_COMPOSER_DEPLOY_KEY` Actions secret. The split repository's webhook tells Packagist to update `heyjordanparker/php-sharp-composer`, so a tag here becomes a plugin release of the same version. The same job splits `sharp/mago/` and pushes it to `master` of `heyJordanParker/mago-sharp`, a read-only mirror, with the `MAGO_SHARP_DEPLOY_KEY` secret, so Packagist updates `heyjordanparker/mago-sharp`, and pushes the mirror's tag with the release's SHA-256s. Neither push forces, and the branch push skips a branch the split doesn't contain, as [docs/architecture/mago.md](../docs/architecture/mago.md) says.

php-src's own workflows, their actions and scripts, and `.circleci/`, which test platforms PHP# doesn't run on, are deleted, and a merge from upstream keeps them deleted.
