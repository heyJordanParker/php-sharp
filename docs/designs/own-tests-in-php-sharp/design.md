# PHP#'s own tests are PHP# tests

The thread is #th_rri3sryoj3dz.

## Problem

The agents who build PHP# don't use its `[Test]` and `sharp test` for the language and its library. So a fault in them reaches a project first: constructor could not test on a real database, and we didn't know. On `master`, 549 of PHP#'s tests are `.phpt` files, each a plain PHP program that PHP's `run-tests.php` runs and whose printed text is compared. 82 more are PHP# programs whose printed text is compared. They need PHP, which leaves PHP# with #th_ika7yk3twbiz. They also cost about 375 of the suite's 1,800 processor seconds, #th_qxth7y5icvig-4q1d. About 2,000 more are Rust tests that hand PHP# code to the compiler and check what it says or does.

Source: the language owner, 12-23, "Also, separately, our php# tests need to be in php#." and 11-25, "we hsould be using php# as much as humanly possible internally, not fucking php."

## The standard library

### Capabilities
none.

### Precedent
.NET, whole. Its library's tests are C# test methods beside the library, and `dotnet test` runs them. Its compiler, Roslyn, is tested by C# test methods that compile a source text and check the errors. Its SDK is tested by C# test methods that run the `dotnet` command in a temporary folder.

### API changes
none.

### Depends on
unchanged.

Its tests live in its own project, `sharp/composer/tests/`, which already holds 28 test files.

## The language and the command

### Capabilities
none. "A PHP# developer can run a project's tests." gets its first large user.

### Precedent
.NET, as above.

### API changes
none. The tests are a PHP# project of the one shape, `sharp/language-tests/`:

```text
sharp/language-tests/
  sharp.toml
  app/        the classes the tests use
  tests/
    Language/ what a program does when it runs
    Errors/   what a build refuses, and the text it prints
    Laws/     what the law checker proves and refuses
    Command/  what each sharp command does
  plain/      one package of plain PHP, for what plain PHP code sees
```

### Depends on
The `sharp` under test, the standard library, and `plain/`, a package in a folder as `sharp.toml` allows.

## Overlaps

- **#th_bx2vxchdehki** lets a test module bind the real `Files`, `Process` and databases. These tests need it, so it is built first.
- **#th_qxth7y5icvig** owns the suite's speed. The double compile of the `.phpt` files is not repaired there, because it goes away here.
- **#th_sr6upt2nwgmx** skips a test that no edit can reach. Whoever builds PHP# edits the compiler and the engine, not the tests, and the version stays the same between releases. So its key holds the build id of `sharp` and of the engine, in place of the version: a new build of either runs every test here. That design is changed to say so.
- **#th_ika7yk3twbiz** checks its native builds with these tests. A `.phpt` can't run there without PHP, and this project can, so each group moves before that build is judged on it.
- **#th_mxoecvugml7a**, task 2, turns `sharp/composer` into a PHP# project with `app/`. The library's tests don't wait for it.

## UX changes

none.

## Architecture

1. **One Precedent?** Yes, .NET.
2. **Does each Precedent still hold?** Yes. The suites' line, Google's testing practice, stays: one behavior, one test, through what a user reaches.
3. **From first principles:** a test is a starting state, a call and an expected value. The runner, the build and the report are `sharp test`'s.
4. **Does today's Architecture support that?** Yes, tried on 0.24.148: a project of 82 tests, 41 of which build a small project of their own, ran in 2.2 s on 4 cores for 4.9 processor seconds.
5. **One call per action?** The project's `Project` class gives a test its small project: `build(files)`, `run(files)` and `sharp(arguments)`.

### How each kind moves

| Today | Files | After |
| --- | --- | --- |
| Plain PHP calls a PHP# fixture and prints | 234 | `Language/`. Where the test is about plain PHP calling PHP#, the caller is in `plain/` |
| A PHP# program prints, compared with `.run.stdout` | 82 | `Language/`, or `sharp/composer/tests/` for a library type |
| A build's errors | 89 | `Errors/`. Several refusals of one rule share one small project |
| A program or project runs | 147 | the same, by what it tests. A program that must exit or get a signal runs through `Project.run` |
| The `sharp` command | 25 | `Command/` |
| `sharp/mago/tests/*.rs` but `laws.rs`: Rust tests that start `sharp` on a small project | about 350 | `Command/`, `Errors/` or `Language/`, by what each checks |
| `laws.rs`, Rust tests that build a law's project | 205 | `Laws/`. Laws with one starting state share one project |
| `analyzer/tests/sharp.rs` and `semantics/tests/sharp.rs`: PHP# code, and the errors it gets | about 1,480 | `Errors/`. One test for each rule, whose one project holds a file for each of its cases |
| The refusals in `syntax/tests/sharp.rs` | part of 269 | `Errors/`, the same way |
| PHP's opcache, JIT and preload | 34 | stay `.phpt`, and are deleted with PHP's engine |

These stay in Rust, about 3,800 tests, because what they check exists only inside the compiler and no PHP# program can see it:

- the shape of a syntax tree and its tokens, how two types combine, and a file's fingerprint
- which stored results an edit makes the compiler work out again
- the code a method is lowered to
- the analyzer's 2,582 case files, which are plain PHP and test no PHP#

`sapi/http/tests/http.rs` stays too: it sends malformed bytes that no PHP# client can send, and it goes when the server does. The spec's examples stay in the spec, checked by `sharp/bin/spec`.

### What a move keeps

- Each `.phpt` is read, its behaviors are listed in the commit, and each gets a test with an expected value written by hand. A behavior another test already checks is named with that test.
- `sharp/bin/test` runs both projects in the modes it runs today: without opcache, with it, and on Linux with both JITs. It sets them through the engine's ini folder. The modes go when the engine goes.
- They run on the debug engine, and a memory leak it reports fails the run, as `run-tests.php` fails it today. The nightly AddressSanitizer run runs both projects.
- A file is deleted in the push that holds its tests. `Zend/tests/sharp`, its Composer files and its helpers go with the last one.

### Order

Each is a push of its own that finishes its area: `Command/`, then `Errors/`, then `Laws/`, then the library's, then `Language/`.

## Verification

1. For each area, break three behaviors in the code, one at a time. The new test that checks each is red.
2. A test that leaks memory, and one that crashes the engine, each fail the run and are named.
3. `git ls-files Zend/tests/sharp` lists only the 34 engine tests.
4. Every mode and the AddressSanitizer run are green.

## Done when

1. Each test of the language, its library and its command is a `[Test]` that `sharp test` runs, but the kinds named above with their reason.
2. CI runs both projects on Linux and the Mac, and each behavior a deleted file covered has its test.
3. The `.phpt` files cost about 375 processor seconds on the test host in both macOS modes, and what replaces them costs at most 100. What replaces the Rust tests costs no more than they do.
4. A change to the compiler that breaks one rule makes `sharp test` red with no `--all`.

## Revisions

1. First version.
2. The Rust tests that check PHP# code move too, each kind that stays has its reason, and a new build of the compiler runs every test.
