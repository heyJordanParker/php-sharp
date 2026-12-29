# A request's count follows every process of the server

## Request

> "I WANT RAW SPEED" (the language owner, 2026-12-24)

> "time everything in processor seconds" (the language owner, 2026-12-27)

The speed check `SPEED_REQUEST` is how a merge proves it costs a request no more instructions than the commit before it.

## Related requests

- The Landed cost check counts only jobs counted on both sides (its own design). It reads land totals, and no request counts.

## Problem

`SPEED_REQUEST` fails every push and every land run on master with `DivisionByZeroError`, so no thread can land. Before it crashed, it passed every run while it counted 0 instructions a request, so no merge since 2026-12-27 22:49 has had its request cost checked.

## Why

A rise in what a request costs is the number PHP#'s speed is judged by. A check that counts 0 lets every rise through, and a check that crashes stops every land.

## Goal

Every run counts what the server spends on a request, whatever processes php-http starts, and a run that counts nothing fails with words that say so.

## Current state

- `benchmark/runtime.sh` starts php-http under callgrind with `--callgrind-out-file="$work/callgrind.out"`, dumps it with `callgrind_control --dump "$server"` after 200 and after 3,200 requests, and divides the second dump's instructions by 3,000.
- Since the change that puts every server under a first process, php-http's first process starts a worker, and the worker serves the requests. callgrind follows only the process it started, so the second dump holds the first process's idle wakes: 0 instructions a request, or about 1 when one wake falls in the window.
- The script prints and writes any count, 0 included. The push run kept 0 as its `speed-request` artifact, the next run took it as its baseline, and `$count / $before` divided by 0.
- `benchmark/text-order.sh` and the release-image half of `runtime.sh` start valgrind on php-http the same way, so the next text order would be laid out from the first process, and the release-image count measures it too.

Proof, on arm64 builds from CI:

```text
build without the first process    39,465 instructions a request
build with it                      0       (the second dump: 85 instructions)
same build, children traced        39,531  (worker 129,071,687, first process 3,529)
```

## Root cause

`runtime.sh` takes the process it starts for the server that serves, and takes any number for a count. The first-process change made the first false, and the second let the false count through as a pass and then as a baseline.

## Solution

The count is what the whole server spends: every process php-http runs is counted, and their counts are added.

1. Each of the three valgrind calls on php-http gets `--trace-children=yes`, and its out file name gets `%p`, so each process writes its own file: `callgrind.out.%p` in `runtime.sh`, `cg.out.%p` in `text-order.sh`, `cachegrind.out.%p` in the release-image half.
2. `runtime.sh` dumps with `callgrind_control --dump` with no process named, which dumps every callgrind run, and the awk program reads the second dump of every process and adds them before it divides by 3,000. callgrind numbers a function `fn=(N)` within one file, so the awk program keys `names` and `cost` by `FILENAME` and the number together, and `park_internal` stays left out, as today. Each of the three runs of `instructions()` writes into its own folder under `$work`, so a run adds only its own processes' files.
3. `text-order.sh` lays out the functions from all the processes' files together, and the release-image half adds the processes' `summary:` lines. With `%p`, both copy the container's out folder with `docker cp` instead of one file, and `benchmark/text-order.php` reads every file of a run.
4. A count is valid only when the processes it adds served the requests: their second dumps call `worker_request_startup`, which `sapi/http/http_sapi.c` runs once for each request, exactly 3,000 times. Otherwise `runtime.sh` exits 1 with "valgrind counted <n> of 3,000 requests: it follows none of the processes that serve them." The check counts requests, never instructions, so it has no floor to pick: a supervisor's idle wake (0 or 1 instruction a request) fails it, and so does any later layout whose worker valgrind misses. No run can write such an artifact again.
5. The `speed-request` artifacts master's push runs wrote with a count of 0 are deleted, once, with `gh api -X DELETE repos/<repo>/actions/artifacts/<id>`. They are wrong data, and the baseline search then finds the newest true count, from before the first-process change. That count left out the first process, which costs about 1 instruction a request, inside the 0.5% the spread allows.

No new setting, no fallback to the old file name, and no guard on the division: a baseline that served no requests can't exist once step 4 holds and step 5 has run.

## Ways

- **Trace every child and add their counts** (chosen): counts what the machine pays for a request, and holds for any process layout php-http has later.
- **Find the worker's pid and dump only it**: ties the script to today's layout again, which is the root cause.
- **Skip the division when the baseline is 0**: a guard around a count that is still false.
- **Refuse a count under a floor, such as 100 instructions a request**: a number nobody can derive, which a cheaper request path would one day cross; the request count of step 4 tests the fact itself.

## User's perspective

A builder lands a change. Today its land run fails `SPEED_REQUEST` with `DivisionByZeroError`, whatever it changed. After this, the run prints the commit before's count and its own, and fails only on a real rise.

## UX

The one new text a builder can see is the request-count error in step 4.

## Architecture

The speed check lives in `benchmark/runtime.sh` and `benchmark/text-order.sh`, run by `.github/workflows/sharp.yml`. It adds no check that refuses an agent anything new: the request-count error refuses a count, and the case that hit it is master's push runs since 2026-12-27 22:49. No data, files, or Decisions are added; the artifacts that counted no requests are deleted.

### Breadboard

none

## Speed targets, `benchmark`

### Capabilities

none: the folder holds no Capabilities.md. The capability it serves stays as it is: a merge that raises what a request costs fails CI.

### Precedent

none: the folder holds no Precedent.md, and `$SHARP_LOOP/precedents.md` names none for it. valgrind's own `--trace-children` and `%p` are what its manual gives for a program that forks.

### API

```diff
 benchmark/runtime.sh --built <install> <sharp> <oha> [--routes <n>] [--baseline <file>] [--write <file>]
 benchmark/text-order.sh <image> ...
```

Neither call changes.

### Depends on

valgrind, oha, and php-http from the install it is given, as today.

## Related work

- The change that put every server under a first process caused this, and stays as it is.

## Overlaps

None: the Landed cost check reads job times, never request counts.

## Verification

1. On the test host, the builder's repro script on the arm64 build with the first process counts within 0.5% of 39,531, and prints the processes it added.
2. The same script with `--trace-children=yes` taken out fails with the request-count error and exit 1, and so does a run whose window catches one supervisor wake.
3. `text-order.sh` on that build writes an order whose first functions are the worker's request path, as the order from the build before the first-process change does.
4. After the artifacts are deleted, a land run of this change finds a baseline from before the first-process change and passes `SPEED_REQUEST`.
5. The push run of the merge writes a `speed-request` artifact above 0.

## Done when

Master's push run passes `SPEED_REQUEST` with a count above 0, and the next land run after it passes `SPEED_REQUEST` against that count.

## Revisions

- rev1: first version.
- rev2: the validity check counts served requests, the awk keys functions by file, each run has its own folder, and the release-image and text-order halves copy folders.
