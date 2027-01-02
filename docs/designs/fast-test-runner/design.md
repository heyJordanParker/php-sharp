# Fast, content-addressed `sharp test`

## Request

> Approve
> (Architect, 01-02)

Make `sharp test` fast and content-addressed: historical per-test duration partitioning, an 8-state content-addressed pass cache with incremental test reachability, and zero-copy startup (static word-interner image, flat CSR reference graph, mmap'd pack indexes/stdlib codex, `memfd_create` on Linux), targeting 2,000 tests in ~25 ms and 0 reruns on undo.

## Related requests

- Remove PHP from PHP#'s compiler so no PHP engine runs a PHP# program.
- Eliminate test static-state leaks across tests in the same worker process.

## Problem

`sharp test` spawns 20 worker processes in fixed shards even for small runs, reloads the full prelude and reference graph on every invocation, and keys pass results by test name rather than content hash (so undoing an edit reruns all affected tests). On 10,000 small tests this burns ~8-11 CPU seconds and 2.1-2.4 s wall time.

## Why

Sub-50 ms incremental test runs and 0-test reruns on undo or branch switch keep tight edit-test feedback loops without wasting CPU on busy machines.

## Goal

Achieve ~25 ms `--all` on 2,000 quick tests, ~55 ms single-edit, ~10 ms no-op, and 0 reruns on undo, cleanly on native test binaries without Unix-only PHP zygote forks.

## Current state

`sharp test` uses fixed process shards, deserializes prelude names and reference graphs into ~17,500 heap allocations per run, walks reachability from scratch per edit, and caches passes by test name only.

## Root cause

Worker scheduling ignored historical per-test durations, pass caching keyed by name instead of reachable-input content hash, and startup deserialized static prelude/graph tables dynamically every run.

## Solution

1. **Historical per-test duration partitioning:** Store each test's last duration beside its pass record; size the worker pool from total expected duration and statically partition tests across workers (splitting classes with slow tests across workers).
2. **8-state content-addressed pass cache + incremental reachability:** Key each test's pass record by the content hash of its reachable inputs (8-state history ring per test) so undoing an edit or switching branches reruns 0 tests. Cache per-test-class reachable files so body-only edits re-walk only affected test classes, and walk each test class constructor once for all its `[Test]` methods.
3. **Zero-copy startup & flat CSR reference graph:** Embed PHP#'s prelude word table as a build-time static image, replace 17,500 reference-graph heap allocations with a flat CSR table + COW delta, mmap pack indexes and stdlib codex, and use `memfd_create` on Linux for the test list.
4. **Test isolation fix:** Reset project PHP# class statics between tests in the same worker process.

## Ways

| Requirement / Capability | CURRENT | Historical duration + content cache + CSR (picked) | Bun 5 ms wall-clock + work-stealing | PHP zygote `fork()` |
|---|---|---|---|---|
| 50 small tests CPU-seconds | 0.9 s | 0.04 s | 0.1 s | 0.05 s |
| 10,000 tests w/ slow class elapsed | 3.7 s | 1.7-2.6 s | 4-14 s | 2-3 s |
| Immune to busy-host wall-clock jitter | yes | yes | no | yes |
| 0 tests rerun on undo / branch switch | no | yes (8-state ring) | no | no |
| Works on native binaries & all OSes | yes | yes | yes | no (Unix PHP only) |

## User's perspective

Running `sharp test` after an edit finishes in tens of milliseconds; reverting an edit or switching back to a previously tested branch reruns 0 tests; tests in the same worker never leak class statics.

## UX

No new CLI flags or config keys. `sharp test` and `sharp test --all` work identically, only faster and with 0 reruns on reverted edits.
- No `UX.md` changes.

## Architecture

- **Historical duration partitioning (`test_run.rs`):** Record per-test duration (microseconds) alongside each pass entry. Compute worker count from total expected duration and assign tests via LPT (longest-processing-time-first) bin packing, splitting individual `[Test]` methods of slow classes across workers. No dynamic IPC work-stealing loop.
- **Content-addressed pass cache (`8-state ring`):** Key pass records by BLAKE3/SHA-256 of reachable input hashes; keep the last 8 passing hashes per test so undo and branch switching hit the cache with 0 reruns.
- **Incremental reachability (`crates/orchestrator`):** Persist per-test-class reachable file sets; on body-only edits, re-walk only test classes whose reachable files changed; walk each test class constructor once.
- **Zero-copy startup (`crates/word`, `crates/codex`, `crates/objects`):** Build-time static word-interner image for prelude names, flat CSR reference graph with COW delta overlay, mmap'd pack indexes (binary search without full parse) and stdlib codex, and `memfd_create` on Linux for the test list (avoiding `/tmp` stalls).
- **Worker static reset:** Reset project PHP# class statics between tests in a worker.
- **Explicitly excluded:** No Unix-only `php-http` zygote `fork()`, no `libc::_exit`, and no starting tests before analysis writes complete.

### Architect's five questions

1. **One Precedent:** Yes. Blood's content-addressed test cache + static LPT duration scheduling.
2. **Module Precedent holds:** Yes. Extends `sharp test` inside `sharp/mago` with zero new user-facing concepts.
3. **First principles:** Per-test historical durations and reachable-input hashes are already known to `sharp`; using them removes both speculative process spawning and redundant test reruns.
4. **Architecture support:** Yes. Cleanly integrates with `crates/word`, `crates/codex`, `crates/objects`, and `test_run.rs` on both `master` and native.
5. **Simple, consistent API:** Zero new flags or attributes; existing `sharp test` gets faster and more reliable automatically.

### Breadboard

none

## sharp test runner, `sharp/mago/crates/orchestrator`

### Capabilities

none (improves speed and caching of existing `sharp test` capabilities).

### Precedent

No change to existing `sharp/mago/Precedent.md` entries.

### API

```diff
  - The commands `sharp --help` lists.
    `sharp test --watch` runs the tests again each time a file changes, and combines with every other option of `sharp test`.
  - sharp.toml, the project's settings.
    - `cores` and `limit` of a task.
  - .sharp/, the compiled project the runtime reads.
```

### Depends on

`crates/word`, `crates/codex`, `crates/objects`, `crates/orchestrator`.

## Related work

- Decisions: none.
- Designs: harvests proven pieces from `origin/goal-test-speed` and `teardown-blood` empirical benchmarks.
- Other projects: none.

## Overlaps

none.

## Verification

1. Benchmark on a 2,000-test / 800-file project showing `--all`, single-edit, and no-op timings (median and CPU-seconds) before vs after, plus 10,000-test slow-class partitioning benchmark.
2. Regression test proving undoing an edit or switching back to a prior state reruns 0 tests (8-state content-addressed pass cache).
3. Regression test proving project PHP# class statics reset between tests in the same worker.
4. `sharp/bin/pre-land` passes on macOS and arm64 Linux.

## Done when

All four verification checks pass and `sharp/bin/pre-land` is green on macOS and arm64 Linux.

## Revisions

- 1: Initial design after Architect approval, combining historical per-test duration partitioning (`teardown-blood`) with 8-state content-addressed pass caching, incremental reachability, and zero-copy startup (`goal-test-speed`).
