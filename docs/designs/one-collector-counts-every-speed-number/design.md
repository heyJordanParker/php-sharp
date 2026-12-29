# One collector counts every speed number PHP# keeps

## Request

> okay, so we do sharp-perf internally? that's the best shape (12-29)

> and what else does rustic-perf do? is there more useful stuff in it or other similar solutions that we can use? (12-29)

> okay, all of this is sensible; get it built (12-29)

> I want this clean & elegant; no hacks (12-29)

> oversee that new thread & make sure php# doesn't enshittify the design or overengineer it. (12-29)

## Related requests

> I WANT RAW SPEED

> processor seconds, not clock seconds

## Problem

`benchmark/` counts PHP#'s speed with five bash, awk and inline-PHP scripts, and `.github/workflows/sharp.yml` crawls their baselines with `gh api` and awk. Each script starts valgrind its own way, so one of them counted a process that serves nothing, and a 0 became master's baseline. The only baseline is the last CI artifact, so twenty rises under the bar add up unseen.

## Why

A builder of PHP# sees each commit's cost beside every earlier commit, and the functions that grew when a number rises.

## Goal

The language owner's goal of raw speed that no merge takes away unseen.

## Current state

`speed.php` with `c2k.php` and `laws/` counts compiler edits, peak memory and Lean heartbeats. `runtime.sh` counts a request's instructions on a commit's build and a release image. `cli.sh` counts the CLI programs against their Rust twins. `web.sh` compares the release with Axum, PHP-FPM and FrankenPHP. `text-order.sh` with `text-order.php` profiles `php-http` for the linker's symbol order. `sharp/bin/speed-rises` reads the `Speed rise:` lines of commit messages.

## Root cause

Every script decides on its own how to start valgrind, which process to count, how to read callgrind's output, and where its baseline lives. Nothing one place owns ties a count to the work it measured.

## Solution

`sharp-perf`, one internal Rust binary in `benchmark/`, copies `rustc-perf`: a collector, a history of every master commit, a comparator, and a local callgrind diff. It replaces the five scripts and the workflow's crawlers. It is never shipped to users.

## Ways

| Wanted | A: one internal binary, as `rustc-perf` | B: a `sharp-bench` CLI any project uses |
| --- | --- | --- |
| One valgrind driver and parser | yes | yes |
| History of every commit | yes | yes |
| No second test store beside `sharp test` | yes | no |
| Only one consumer to serve | yes | no |

B serves projects that already get speed checks from `sharp test`. A wins.

## User's perspective

A builder lands a change. The land run prints each count against master's history, and on a rise prints the functions that gained instructions.

## UX

```text
$ benchmark/sharp-perf compare --suite request
request  39,531 instructions  master 39,484  +0.1%  within noise
```

```text
$ benchmark/sharp-perf diff --suite request abc1234 def5678
+1,812  value::Array::push
  +403  server::read_headers
```

A run that counts no work fails with its own words:

```text
sharp-perf: request counted 0 instructions over 3,000 requests; the run measured nothing
```

### Breadboard

`collect <suite>` writes one result, `history` keeps it per master commit, `compare` reads both, `diff` reads two callgrind profiles.

## Architecture

One crate, `benchmark/sharp-perf`, in the `sharp/mago` workspace. Four parts, each one file:

- Collector: runs each suite's target under one valgrind driver, always with `--trace-children=yes` and a folder per run, and reads callgrind and cachegrind output with one parser. It starts valgrind with `--instr-atstart=no` and sets `SHARP_PERF_WINDOW=<warmup>:<requests>`, as `SHARP_PERF_WINDOW=200:3000`. `php-http` reads that variable once at start, and after the warmup requests it wraps each measured request in Valgrind's client requests `CALLGRIND_START_INSTRUMENTATION` and `CALLGRIND_STOP_INSTRUMENTATION`. A worker's park, `park_internal`, falls outside the window, so `callgrind_control --dump` and the awk filters on `park_internal` and `worker_request_startup` go. A run without the variable pays one branch a request, and the client requests are no-ops outside valgrind. It also records binary and `.text` size and peak memory.
- History: one SQLite file, `sharp-perf.sqlite`, holding each master commit's results, kept as a CI artifact. `SPEED` and `SPEED_REQUEST` run in parallel on a master push, so each writes only its JSON result, and one step after both, `history`, reads the last artifact, adds both results and uploads it once. No two jobs extend the same file. A result that counted 0 is refused before it is written.
- Comparator: median, spread and the significance bar of `rustc-perf`'s `compare`, the `Speed rise:` lines of commit messages, and the exit status CI reads.
- Diff: `rustc-perf`'s `profile_local`, the callgrind profiles of two commits, function by function.

Suites: `compiler` (`speed.php`, `c2k.php`, `laws/`), `request` (`runtime.sh`), `cli` (`cli.sh`), `web` (`web.sh`), and `text-order` (`text-order.sh`, `text-order.php`).

## benchmark

### Capabilities

- A builder counts a compiler edit's instructions, peak memory and Lean heartbeats. <ins>moved into `collect compiler`</ins>
- A builder counts a request's instructions on a commit's build and a release image. <ins>moved into `collect request`</ins>
- A builder counts each CLI program against its Rust twin. <ins>moved into `collect cli`</ins>
- A builder compares the release with Axum, PHP-FPM and FrankenPHP. <ins>moved into `collect web`</ins>
- A builder profiles `php-http` for the linker's symbol order. <ins>moved into `text-order`</ins>
- A builder sees a land run's counts against every earlier master commit. <ins>new</ins>
- A builder sees the functions that gained instructions between two commits. <ins>new</ins>
- A builder sees binary and `.text` size beside instructions. <ins>new</ins>

### Precedent

`rustc-perf`, its collector, result database, `compare` and `profile_local`. Its dashboard, `@bors try` and bare-metal fleet are not copied.

### API

- `sharp-perf collect <suite>` <ins>new</ins>
- `sharp-perf compare --suite <suite>` <ins>new</ins>
- `sharp-perf diff --suite <suite> <commit> <commit>` <ins>new</ins>
- `sharp-perf text-order <image>` <ins>new</ins>
- `speed.php`, `runtime.sh`, `cli.sh`, `web.sh`, `text-order.sh`, `text-order.php` <del>deleted</del>
- `sharp-perf history <result>...` <ins>new</ins>
- `natives-lines.php`, called by `sharp/bin/library-speed` <ins>unchanged</ins>

### Depends on

valgrind, SQLite through `rusqlite`, the `sharp/docker` image.

## sharp/bin

### Capabilities

- A builder checks that the speed counts work on a test project. <ins>`sharp/bin/check` calls `sharp-perf collect compiler` in place of `benchmark/speed.php`</ins>
- A builder reads a commit's `Speed rise:` lines. <ins>moved into `sharp-perf compare`</ins>

### Precedent

`rustc-perf`'s collector, as `benchmark` copies it.

### API

- `sharp/bin/check`'s speed checks <ins>changed: call `sharp-perf`</ins>
- `sharp/bin/speed-rises` <del>deleted</del>

### Depends on

`sharp-perf`.

## .github/workflows

### Capabilities

- CI fails a merge that slows a count past its bar. <ins>reads `sharp-perf compare`</ins>

### Precedent

`rustc-perf`'s CI collector.

### API

- `SPEED`, `SPEED_REQUEST` and `web-benchmark.yml` call `sharp-perf`. <ins>changed</ins>
- The `gh api` and awk baseline crawlers in `sharp.yml`. <del>deleted</del>
- One `history` step after `SPEED` and `SPEED_REQUEST` that uploads `sharp-perf.sqlite` once. <ins>new</ins>

### Depends on

`sharp-perf`.

## Related work

The request count's fix, which follows every server process, lands first and is the collector's first suite.

## Overlaps

`sharp test` keeps every PHP# project's own speed checks. `sharp-perf` holds only PHP#'s compiler and engine counts.

## Verification

- Each suite's count on the same commit is within noise of today's script's count.
- A run whose target counted nothing fails, and the history keeps no result from it.
- `diff` between the commits before and after a known rise names the functions that grew.
- The history holds each master commit after two master runs, with both suites' results in one file.
- A `php-http` run without `SHARP_PERF_WINDOW` counts the same instructions a request as before, minus one branch.

## Done when

- The five scripts, `sharp/bin/speed-rises` and the workflow's crawlers are deleted, and CI's checks and `sharp/bin/check` run through `sharp-perf`.
- Verification passes on CI's Linux runner and the Mac.
- A land run takes no more processor seconds for its speed checks than today.

## Revisions

- 1: Neon's settled shape, `rustc-perf`'s four parts and the client requests, nothing beside it.
- 2: Neon's review: the counting window `php-http` opens, one history step after both speed jobs, and `sharp/bin/check` and `sharp/bin/speed-rises` moved onto `sharp-perf`.
