# The engine's errors name a command every project has

The thread is #th_4ehvq74nagd5.

## Problem

A program that isn't compiled ends with a message whose command doesn't exist, in a project `sharp new console` made with the published 0.24.112:

```text
app/Commands.sharp isn't compiled. Run vendor/bin/sharp build.
```

A new web project's web host says the same, `php-http: … run vendor/bin/sharp build`. Since that release `sharp` is no package of a new project: a console project has no `vendor/` folder, and a web project's holds no `vendor/bin/`. The developer, or an agent that does what the message says, gets "no such file". The path is from when `sharp` came only as a Composer package. Source: my run in #th_nwhkpyzn3ntf.

## Modules

- `ext/sharp` and `sapi/http`, the engine and its web host, which print most of these messages. Neither has Module files.
- `sharp/mago`: no change to its Module.md.
  - Capabilities: "A PHP# developer can run the last build without building again", "A PHP# developer can compile a project".
  - Depends on: no change.

Overlaps: none.

## Capability changes

none

## UX changes

```diff
- app/Commands.sharp isn't compiled. Run vendor/bin/sharp build.
+ app/Commands.sharp isn't compiled. Run sharp build.
```

Every message that names `vendor/bin/sharp` changes the same way, and `sharp new key` and `sharp build with MAGO_LOG=debug` too. UX.md holds none of these texts, so it doesn't change.

## Precedent

The .NET CLI, which `sharp`'s commands copy: its errors name the command as typed, as in "Run a NuGet package restore" and "run `dotnet workload restore`", and never the path of the program. No deviation.

## Architecture

```text
ext/sharp/sharp.c                      edit: the messages
sapi/http/src/main.rs                  edit: the two at the start of a run
sharp/mago/src/commands/compile.rs     edit: "fix the errors and run sharp build again"
sharp/mago/crates/sharp-lean/src       edit: issues.rs, runner.rs
Zend/tests/sharp                       edit: the expected texts
```

**A project still on composer.json** has `vendor/bin/sharp`, and `sharp` only when it is installed by itself. It already lives with the bare name: 13 messages of `sharp` say `Run sharp restore`, `run sharp format`, `Run sharp convert` and the like, to every kind of project, and 16 in the engine and the law checker name the path. This makes them one. Its developer typed `vendor/bin/sharp` to get there and knows where it is. The developer of a new project has nothing to go by. The wrapper itself stays, since those projects use it.

`sharp/README.md` describes setting up through Composer from line 212 on, which is its own subject and stays with the composer.json projects it is for.

Rejected: a message that looks for `vendor/bin/sharp` first and names what it finds. It is a second text in 16 places for a kind of project we are moving away from.

## Verification

- `sharp/bin/test` on the `.phpt` files whose texts change.
- `git grep vendor/bin/sharp -- ext sapi sharp/mago/src 'sharp/mago/crates/*/src' sharp/composer/library` finds nothing. It finds 16 lines today, `new key` and `MAGO_LOG=debug` among them.

## Done when

1. Before the push to `master`, on the `sharp` its CI run built, `sharp run --no-build` in a new console project prints `app/Commands.sharp isn't compiled. Run sharp build.`, and doing so makes the next run pass.
2. The same in a new web project, where the web host's message says `run sharp build`, and the app then answers a request.
3. A `fix:` commit with its changelog.
