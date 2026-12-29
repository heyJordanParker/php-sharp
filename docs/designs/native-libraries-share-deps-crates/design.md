# Native libraries reuse prebuilt third-party crates and build once per architecture

## Request

> neon's suggestion is approved; design it & php# build it
> <cite>the language owner, 12-29</cite>

## Related requests

> I WANT RAW SPEED

> processor seconds, not clock seconds

## Problem

Moving the native libraries (`sharp-runtime`, `mago-native`, `sharp-web`) into the `sharp/mago` workspace doubled `NATIVE_LIBRARY (web, aarch64)` from 471 to 965–1,071 CPU-seconds and pushed `LANDED_COST` to 1.28× (over the 1.18 bar). All six `NATIVE_LIBRARY` matrix jobs (`[runtime, interpreter, web] × [x86_64, aarch64]`) cold-compile every third-party crate from scratch at `opt-level = 1` on every land run, and compile shared workspace crates (`sharp-runtime`, `mago-native`) three times per architecture.

## Why

Third-party dependencies change rarely; recompiling them six times per land wastes ~2,000+ CPU-seconds per land and keeps `LANDED_COST` red. Overriding `opt-level = 0` (`2e188a5413c`) only makes repeated cold compiles cheaper while introducing a divergent Cargo profile and slowing down `NATIVE` test runs.

## Goal

Every land run compiles only changed workspace crates for the native libraries, once per architecture, at the workspace's single `opt-level = 1` profile.

## Current state

- `sharp/bin/build-mago` prebuilds third-party crates once per dependency recipe into `deps-crates-<recipe>-<target>.tar.zst` (using `RUSTC_WORKSPACE_WRAPPER=refuse-workspace-members`) for modes `tests`, `bin`, and `release`, and publishes them on `master` pushes (`MAGO_DEPS_PUBLISH=1`).
- `NATIVE_LIBRARY` in `.github/workflows/sharp.yml` runs 6 separate jobs (`[runtime, interpreter, web] × [x86_64, aarch64]`), each calling `sharp/bin/native-program --library <name>` into `$build/native-library` with no `deps-crates` package.
- `NATIVE` downloads three separate artifacts (`native-library-{runtime,interpreter,web}-linux-<arch>`) and unpacks them into `sharp/build/linux-<arch>/native-libraries`.

## Root cause

`NATIVE_LIBRARY` never hooked into `build-mago`'s `deps-crates` mechanism, and splitting `runtime`, `interpreter`, and `web` across three separate runners per architecture prevents them from sharing one `target-dir` even though `web` already depends on `runtime` and `interpreter`.

## Solution

1. Extend `sharp/bin/build-mago`'s existing `deps-crates` builder with one new mode, `native-libraries`, covering the exact three Cargo library commands (`sharp-runtime`, `mago-native --features interpret`, `sharp-web`) for the host/musl target at the workspace's `opt-level = 1` profile.
2. Collapse the 6 `NATIVE_LIBRARY` matrix jobs in `.github/workflows/sharp.yml` into 2 jobs, one per architecture (`x86_64`, `aarch64`), sharing a single `$build/native-library` target-dir.
3. Add `sharp/bin/native-program --libraries` which restores/builds the `native-libraries` `deps-crates` package into `$build/native-library` via `build-mago`, then builds `runtime`, `interpreter`, and `web` sequentially into `$build/native-libraries`.

## Ways

| Wanted | CURRENT | A: `deps-crates` + 1 job/arch (chosen) | B: `--config opt-level=0` (`2e188a5413c`) |
| --- | --- | --- | --- |
| Third-party crates compiled once per recipe | no | yes | no |
| Shared workspace crates compiled once per arch | no (3×) | yes (1×) | no (3×) |
| Single workspace Cargo profile (`opt-level = 1`) | yes | yes | no |
| No second caching system | yes | yes | yes |

B is rejected: it leaves repeated cold compiles in place and splits Cargo profiles.

## User's perspective

Builders see `LANDED_COST` pass below 1.18 with faster land runs, and `NATIVE` tests continue linking `opt-level = 1` archives.

## UX

No developer-facing CLI or language changes. CI displays `NATIVE_LIBRARY (x86_64)` and `NATIVE_LIBRARY (aarch64)` instead of 6 per-library jobs.

## Architecture

```mermaid
flowchart TB
  ci["NATIVE_LIBRARY (x86_64 | aarch64)"] --> np["sharp/bin/native-program --libraries"]
  np --> bm["sharp/bin/build-mago --crates native-libraries"]
  bm -->|restore or build + publish on push| pkg[("deps-crates-<recipe>-<target>.tar.zst")]
  pkg --> td["$build/native-library (shared target-dir)"]
  np -->|1. runtime, 2. interpreter, 3. web| td
  td --> art["native-libraries-linux-<arch> (all 3 .a archives)"]
  art --> native["NATIVE (x86_64 | aarch64)"]
```

- **A1 (`sharp/bin/build-mago`)**:
  - Add mode `native-libraries` to `crates_commands` and the recipe loop (`for name in tests bin release native-libraries`), hashing the exact three Cargo commands `native-program` runs (`sharp-runtime --lib --crate-type staticlib`, `mago-native --features interpret --lib --crate-type staticlib`, `sharp-web`), including `--target <arch>-unknown-linux-musl` and `CC_<triple>=gcc` on Linux (matching `native-program` lines 16–27) and `MACOSX_DEPLOYMENT_TARGET=12.0` on macOS.
  - Expose `--crates native-libraries --target-dir <dir>` so `native-program` invokes the exact same `deps-crates` restore/build/publish path into the fixed `$build/native-library` directory (preserving `build-mago`'s fixed-path invariant for build scripts).
  - Do NOT pass `--config 'profile.dev.package."*".opt-level=0'`; drop commit `2e188a5413c`.
- **A2 (`sharp/bin/native-program`)**:
  - Add `--libraries` mode: call `sharp/bin/build-mago --crates native-libraries --target-dir "$build/native-library"`, then run `build_library runtime`, `build_library interpreter`, and `build_library web` sequentially against that same `"$build/native-library"` target-dir.
  - Keep `--library <name>` (or remove if no other caller uses it; verify with `grep` before removing).
- **A3 (`.github/workflows/sharp.yml`)**:
  - Change `NATIVE_LIBRARY` matrix from `library × architecture` (6 jobs) to `architecture` only (2 jobs: `x86_64` on `ubuntu-24.04`, `aarch64` on `ubuntu-24.04-arm`).
  - Give `NATIVE_LIBRARY` `permissions: contents: write` and pass `GH_TOKEN: ${{ github.token }}` and `MAGO_DEPS_PUBLISH: ${{ github.event_name == 'push' && '1' || '' }}` (matching `NATIVE` line 1572) so `master` pushes publish updated `deps-crates` packages when dependencies change.
  - Run `sharp/docker/run sharp/bin/native-program --libraries` and upload one artifact `native-libraries-linux-${{ matrix.architecture }}`.
  - Update `NATIVE` to download and unpack that single artifact instead of looping over 3 artifacts.

### Breadboard

none

## CI & build scripts (`sharp/bin`, `.github/workflows`)

### Capabilities

Unchanged: CI builds all three native library archives (`libsharp_runtime.a`, `libmago_native.a`, `libsharp_web.a`) for Linux `x86_64` and `aarch64` and hands them to `NATIVE`.

### Precedent

`sharp/bin/build-mago`'s existing `deps-crates` prebuilt dependency package mechanism (modeled on Homebrew bottles: hash recipe, download if published, build with `RUSTC_WORKSPACE_WRAPPER=refuse-workspace-members` and publish on `master` push).

### API

- `sharp/bin/build-mago --crates native-libraries --target-dir <dir>` (new internal flag)
- `sharp/bin/native-program --libraries` (new internal flag)
- Artifact: `native-libraries-linux-<arch>` replaces `native-library-{runtime,interpreter,web}-linux-<arch>`

### Depends on

`sharp/bin/build-mago`, `sharp/bin/native-program`, GitHub Releases (`deps-crates-*`), `sharp/docker/run`.

## Related work

Decisions: none.
Designs: none.
Other projects: none.

## Overlaps

none

## Verification

1. **First run (cold recipe)**: `NATIVE_LIBRARY (x86_64)` and `NATIVE_LIBRARY (aarch64)` build the `native-libraries` `deps-crates` package, compile all 3 `.a` archives at `opt-level = 1`, and `NATIVE` passes all tests using them. On `master` push, both `deps-crates` packages publish cleanly.
2. **Second run (warm recipe, unchanged deps)**: `NATIVE_LIBRARY` prints `The third-party crates installed from their package deps-crates-...`, Cargo reports third-party crates `Fresh` (only workspace crates compile), and `NATIVE_LIBRARY` total CPU-seconds drop dramatically below the old 6-job sum.
3. **Landed cost**: `LANDED_COST` passes below 1.18 on `master`.
4. **No divergent profile**: `grep -n 'opt-level=0' sharp/bin/native-program` returns nothing.

## Done when

- `NATIVE_LIBRARY` runs as 2 jobs (1 per architecture) using `build-mago`'s `deps-crates` package at `opt-level = 1`.
- Verification checks 1–4 pass on CI, and `LANDED_COST` is green on `master`.

## Revisions

- rev 1: initial design from the language owner's approval.
