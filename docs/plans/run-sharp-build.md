# The engine's errors name a command every project has

The thread is #th_4ehvq74nagd5.

## Problem

A program that isn't compiled ends with a message whose command doesn't exist, in a project `sharp new console` made with the published 0.24.112:

```text
app/Commands.sharp isn't compiled. Run vendor/bin/sharp build.
```

Since that release a new console project lists no package, so it has no `vendor/` folder. The developer, or an agent that does what the message says, gets "no such file". The path is from when `sharp` came only as a Composer package. Source: my run in #th_nwhkpyzn3ntf.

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

A project still on composer.json runs the same words through `vendor/bin/sharp`, whose name is `sharp` there too. The wrapper itself stays: those projects use it, and CI tests it.

`sharp/README.md` describes setting up through Composer from line 212 on, which is its own subject and stays with the composer.json projects it is for.

No setting and no check of which kind of project it is: one text fits both.

## Verification

- `sharp/bin/test` on the `.phpt` files whose texts change.
- `git grep "Run vendor/bin/sharp\|run vendor/bin/sharp" -- ext sapi sharp/mago Zend/tests` finds nothing.

## Done when

1. On the published release, `sharp run --no-build` in a new console project prints `app/Commands.sharp isn't compiled. Run sharp build.`, and doing so makes the next run pass.
2. A `fix:` commit with its changelog.
