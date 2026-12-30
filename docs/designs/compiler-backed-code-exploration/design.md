# Compiler-backed code exploration (`sharp graph`, `sharp read`, `sharp search`)

## Request

The language owner approved three compiler-backed, multi-target CLI commands: `sharp graph <symbol...>`, `sharp read <target...>`, and `sharp search <pattern...>`.

## Related requests

- Rename refactoring lives under `sharp refactor rename`.
- New compiler code lives under `sharp/compiler/`.

## Problem

On large multi-file PHP# projects (2,700+ files), coding agents spend 15 to 26 sequential turns hopping through routes, DI bindings, services, events, listeners, and tests, consuming 1M to 2.2M input tokens per task.

## Why

Collapsing multi-hop reads into 1 to 2 compiler-backed calls cuts total input tokens by 41% to 60% and turns by 52% to 54% on multi-file tasks, while keeping ordinary `Read`/`Grep` for quick 5-turn fixes.

## Goal

Fast, turn-collapsing, compiler-accurate code exploration across large PHP# projects with zero background daemon.

## Current state

`sharp` only offers single-symbol lookups (`sharp show`, `sharp debug outline`) that cannot batch targets, resolve vertical call+event+test graphs, or return enclosing files from parallel searches.

## Root cause

Turn count drives total input tokens. Standalone single-symbol lookups and fragmented method slices add verification round trips (+10% to +41% more input tokens).

## Solution

Add three parallel, multi-target commands under `sharp/compiler/explore/` backed by `.sharp/` tables:

1. **`sharp graph <symbol...> [--depth N] [--no-entry] [--no-tests]`:** Prints a compact (~800-token) compiler-resolved map of incoming routes/callers, downstream imports/DI/calls with their file paths (`--depth` defaults to `1`), Event->Listener/Job edges, direct related tests (only tests referencing the entry symbol or its events/listeners, never transitive ubiquitous types), and `Nearest test:` (the closest existing test in the same module/folder together with its `module` declaration and first `[Test]` method signature so the agent sees test conventions in Turn 1 without grepping `tests/`), followed by the complete entry file(s) inline by default.
2. **`sharp read <target...> [--paths]`:** Resolves N class names, FQNs, or file paths in parallel and prints complete, line-numbered, untruncated files (deduplicated, never sliced). With `--paths`, prints only the deduplicated resolved relative file paths (one per line) so an agent whose editor requires a native `Read` before `Edit` can open all targets in one parallel `Read` turn without reading any file twice. Ambiguous short names list all matching FQNs.
3. **`sharp search <pattern...> [--read] [--files-only] [--include-tests]`:** Runs N regex/literal patterns concurrently (respecting `.gitignore`, skipping `vendor/`). With `--read`, appends deduplicated complete enclosing `.sharp` files below the hit list.
4. **Actionable compiler diagnostics (eliminating read/search steps inside the edit/compile/test loop):**
   - `non-existent-method`: include the receiver type's accessible method names directly in the diagnostic's `Help:` so the agent fixes the call without opening or grepping the callee class.
   - `real-effect-in-test` and `internal-access`: include the concrete fix rule (e.g., the required `module : <Namespace>` binding syntax or visibility fix) inline in `Help:` instead of forcing an extra `sharp guide` round trip.
   - Cross-file signature/type errors (`invalid-argument`, `too-few-arguments`, `too-many-arguments`, `invalid-type`): print the referenced declaration's file, line, and signature line directly in the diagnostic so the agent never opens a second file solely to check a parameter list.

## Ways

- **CURRENT (`grep` + `Read`):** 15 to 26 turns on multi-file tasks (stays default for 5-turn fixes).
- **Single-symbol lookups / method slices / blind dumps:** +10% to +41% worse or -4.5% only. Rejected.
- **`sharp graph` + `sharp read` + `sharp search` (picked):** -41.4% to -60.0% total input tokens and -52.6% to -53.8% turns across 20 large-project runs.

## User's perspective

Agents run `sharp graph <Entry>` in Turn 1 (default `--depth 1`, printing exact relative paths for callers, downstream classes, listeners, and related tests). In Turn 2, agents open files they plan to edit in one parallel native `Read` turn using those paths (or `sharp read --paths <targets...>` when resolving extra class names), and use `sharp read <targets...>` for read-only inspection or `sharp search <patterns...> --read` to inspect all call sites. Each edited file is read once. Zero daemon.

## UX

```text
$ sharp graph ConnectWebhookController
# Graph: ConnectWebhookController (depth=1)
Incoming: <- app/Platform/Controllers/PlatformRoutes.sharp
Downstream: StripeSignature (app/Shared/Services/StripeSignature.sharp), GatewayAccount (app/Shared/Integrations/GatewayAccount.sharp), EventService (app/Shared/Events/EventService.sharp), GatewayEventReceivedEvent (app/Shared/Events/GatewayEventReceivedEvent.sharp), SettleGatewayEvent (app/Tenant/Store/Events/Listeners/SettleGatewayEvent.sharp)
Events: GatewayEventReceivedEvent -> SettleGatewayEvent.handle
Related tests: tests/Store/ConnectWebhookTest.sharp
Nearest test: tests/Platform/TenantTest.sharp
=== app/Platform/Controllers/ConnectWebhookController.sharp (66 lines) ===
...
```

## Architecture

`sharp/compiler/explore/` reads `.sharp/` symbol, route, DI, event, listener, and test tables, runs multi-target resolution and searches in parallel via `rayon`, and emits deterministic line-numbered UTF-8 output.

## sharp, `sharp/mago`

### Capabilities

```diff
  # Capabilities

  ## Projects and packages
  - A developer can install PHP# with one command.
  - A PHP# developer can create a web project in the one shape: app/, tests/ and sharp.toml.
  - A PHP# developer can create a console project in the one shape: app/, tests/ and sharp.toml.
  - A PHP# developer can set a project's name, version, namespace and excluded paths in sharp.toml.
  - A PHP# developer can set the web server in sharp.toml.
  - A PHP# developer can set the extension hosts in sharp.toml.
  - A PHP# developer can write checks of their own, which run in every build.
  - A PHP# developer can name any class, method, property or enum case of the app in a check, and a rename that forgets the check stops the build.
  - A PHP# developer can move a composer.json project to a sharp.toml, once.
  - A PHP# developer can list a project's packages in a composer.json beside sharp.toml.
  - A PHP# developer can pin each package's version in composer.lock.
  - A PHP# developer can install a project's packages.
  - A PHP# developer can require a package and install it.
  - A PHP# developer can use any Composer repository.
  - A PHP# developer can run Composer plugins and scripts.
  - A PHP# developer can set which package versions are stable enough.
  - A PHP# developer can declare which packages a project conflicts with, replaces or provides.
  - A PHP# developer can list a project's packages in sharp.toml, and the packages of one feature alone.
  - A PHP# developer can take a package from a registry, a git repository, a folder or an archive.
  - A PHP# developer can list a package for one platform alone.
  - A PHP# developer can choose the registries and their order, and pin a package to one of them.
  - A PHP# developer can limit the version of a package the project doesn't list.
  - A PHP# developer can force the version of a package, whatever another package asks for.
  - A PHP# developer can hold back new releases, allow prereleases, or test the oldest allowed versions.
  - A PHP# developer can trust that no version with a known vulnerability is picked, unless the project lists it.
  - A PHP# developer can restore the exact files sharp.lock pins, offline once they are cached.
  - A PHP# developer can remove and update a package.
  - A PHP# developer can list the packages, the outdated ones and the vulnerable ones.
  - A PHP# developer can see why a package is installed.
  - A PHP# developer can use a JavaScript or TypeScript package from npm in a page. (not built)
  - A PHP# developer can show a React, Svelte or Vue component from npm in a page. (not built)
  - A PHP# developer can show a component of their own React, Svelte or Vue folder in a page. (not built)
  - A PHP# developer can keep a registry's login outside the project.
  - A PHP# developer can keep several projects in one repository under one sharp.lock.
  - A PHP# developer can build, test, format and restore all of them at once.
  - A PHP# developer can use one project of a workspace from another.
  - A PHP# developer can write a library, whose public classes need no user in its own project.
  - A PHP# developer can install a library that has only a sharp.toml from a folder, git or an archive.
  - A PHP# developer can run every command from any folder inside a project.
  - A PHP# developer can split sharp.toml across several files.

  ## Build
  - A PHP# developer can check a project.
  - A PHP# developer can see the line of code each error is about.
  - A PHP# developer can trust that a program that builds holds no mistake the compiler knows of.
  - A PHP# developer can state what a method or a constructor takes.
  - A PHP# developer can have the build refuse each call that doesn't show it meets that condition.
  - A PHP# developer can have a project's laws proven.
  - A PHP# developer can see the smallest value tried that breaks a law. (not built)
  - A PHP# developer can have the build refuse a method that reads a table and then writes it outside a transaction. (not built)
  - A PHP# developer can compile a project.
  - A PHP# developer can have a project checked and compiled again after each save.
  - A PHP# developer can run any number of sharp commands on one project at once, and none waits for another.
  - A PHP# developer can format a project.
  - A PHP# developer can apply a project's fixes.
  - A PHP# developer can publish a project with only what the runtime reads.
  - A PHP# developer can publish an app as a container image, with no Dockerfile and no Docker.
  - A PHP# developer can push that image to a registry with the login Docker already keeps.
  - A PHP# developer can write that image to a file, or load it into a running Docker or Podman.
  - A PHP# developer can publish one image for several processor types.
  - A PHP# developer can set an image's name, tags, base image, ports, variables, labels and user in sharp.toml.
  - A PHP# developer can convert PHP files into PHP# files.
  - A PHP# developer can rename a declaration and every use of it.
  - A PHP# developer can move a class into another namespace.
  - A PHP# developer can move every class of a namespace into another namespace.

  ## Run and test
  - A PHP# developer can build a project and run it.
  - A PHP# developer can choose the URL a web project listens on.
  - A PHP# developer can run the last build without building again.
  - A PHP# developer can run a lone file with no project around it.
  - A PHP# developer can keep a project running and restart it when a file changes.
  - A PHP# developer can run the tests an edit can reach, and see how many it skipped.
  - A PHP# developer can have the tests an edit can reach run again after each save, or only checked and compiled.
  - A PHP# developer can run all of a project's tests.
  - A PHP# developer can see each failed test with its place, both values and what it printed.
  - A PHP# developer can see how long a test, a build and a task take on an idle computer, with the work of all cores, the work of the slowest one and the waits.
  - A PHP# developer can set a limit on a task's time, which ends the task and fails it.
  - A PHP# developer can have a test that never ends stopped, failed and named.
  - A PHP# developer can test an app against a real database or server.
  - A PHP# developer can be sure a test reaches nothing real that its test module doesn't bind.
  - A PHP# developer can have a test of two calls at once run in every order the calls can take. (not built)
  - A PHP# developer can make an outside service fail in a test. (not built)
  - A PHP# developer can have a test with a parameter run on many values that meet its `when` condition, and see the smallest value that fails. (not built)
  - A PHP# developer can run a list's map or filter on every core.
  - A PHP# developer can run a task from sharp.toml, after the tasks it depends on.
  - A PHP# developer can give a task arguments, with defaults and a list of allowed values.
  - A PHP# developer can set a task's folder and its environment variables.
  - A PHP# developer can run any installed package's program in a task, test-only packages included.
  - A PHP# developer can skip a task when nothing it reads or writes changed.
  - A PHP# developer can list the project's tasks with their descriptions.

  ## Data
  - A PHP# developer can add an empty migration.
  - A PHP# developer can apply a project's pending migrations.
  - A PHP# developer can print a key for the key ring SHARP_KEYS.

  ## Inspect
  - A PHP# developer can read how a part of the language works, with no network.
  - A PHP# developer can see which part of the guide explains a build error.
  - A PHP# developer can see a file's syntax tree.
  - A developer can write a highlighter from what each word of a file is.
  - A PHP# developer can see a file's outline.
  - A PHP# developer can see what a declaration is, by its name, and every use of it.
  - A PHP# developer can draw a machine's graph.
  - A PHP# developer can check the effects a project declares against what its tests ran.
  - A PHP# developer can inspect the configured extensions.
  - A PHP# developer can list the files sharp processes.
  - A PHP# developer can get shell completions.
+ - A PHP# developer can inspect a symbol's resolved call, route, event, and test graph with `sharp graph`.
+ - A PHP# developer can read multiple classes or files in parallel with `sharp read`.
+ - A PHP# developer can run parallel searches with enclosing files via `sharp search`.
```

### Precedent

```diff
+ - Code exploration: compiler-resolved vertical graph + horizontal full-file batch reads and parallel search-with-read.
```

### API

```diff
  - The commands `sharp --help` lists.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

### Depends on

Existing `.sharp/` analysis tables; no daemon.

## Related work

Complements `sharp refactor rename`. Reads the same tables as `a-build-does-the-work-of-its-edit`.

## Overlaps

Owned by `sharp/compiler/explore/` and wired into the CLI dispatcher.

## Verification

1. Failing-first CLI tests for `sharp graph` (routes, DI, calls, Event->Listener, `--depth`, `--no-entry`, `--no-tests`), `sharp read` (parallel class/FQN/path, dedup, ambiguity, full files), and `sharp search --read` (parallel patterns, `.gitignore`, dedup enclosing files).
2. Controlled Sonnet verification on multi-file edit tasks where every patch builds and passes all tests: run each arm 5 times on the same project copy and compare medians, confirming >= 20% median total input reduction vs Control.

## Done when

1. `sharp graph`, `sharp read`, and `sharp search` pass all CLI/integration tests on Mac and Linux CI.
2. Built-and-tested multi-file Sonnet verification (5 runs per arm, comparing medians) shows >= 20% median total input reduction vs Control.

## Revisions

- 1: First revision.
- 2: Drop the implicit `<= 10` auto-read threshold on `sharp search`; enclosing `.sharp` files are appended only when `--read` is passed.
- 3: Default `sharp graph --depth` to `1`, print each downstream symbol's relative file path alongside its name, and add `sharp read --paths` so agents whose editor requires native `Read` before `Edit` resolve paths in Turn 1 and read each edited file exactly once.
- 4: Scope `Related tests:` to direct uses of the entry symbol (and its events/listeners) instead of all transitive downstream types, add `Nearest test:` naming the closest existing test in the same module/folder for test conventions, and require median-of-5 runs per arm in verification.
- 5: Attack the edit/compile/test-loop reads measured across 30 runs: include the `Nearest test:` module block and first `[Test]` signature inline in `sharp graph`, and emit inline diagnostic context (accessible method names on `non-existent-method`, concrete fix guidance on `real-effect-in-test`/`internal-access`, and referenced declaration signatures on cross-file call/type errors) so compile errors don't force extra `grep`/`Read`/`sharp guide` turns.
