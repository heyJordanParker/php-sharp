# 12-13 #2451 `runtime.sh --built` counts the instructions of 3,000 requests from one process's second dump

Base master ac9b020044c (the engines and php-http built there), Studio arm64, `benchmark/runtime.sh --built` in the `php-sharp-linux` image through `sharp/docker/run`, oha at full speed on one connection.

Before, a count was the median of 3 pairs of cachegrind runs, 3,200 requests less 200, over 3,000. On the release engine (`sharp/bin/build-mago --engine`, `php-http --release`) six invocations of one build counted 43,262 / 43,379 / 43,665 / 43,572 / 43,172 / 43,314, a range of 493 (1.14% of the median).

Cachegrind's per-function counts of nine runs of each size ranked the run-to-run movement. In the 3,200-request runs it was tokio's scheduler and timer functions, `_int_malloc`, `Readiness::poll`, `Timespec::sub_timespec`, `Sleep::poll` and `Timeout::poll`: the work a worker does each time it parks, which depends on whether the next request had arrived. In the 200-request runs it was start-up and compile (`lex_scan`, `zendparse`, `sharp_translate`, `sharp_check`), 673k instructions between runs, 224 a request once subtracted. Oha at 200 requests a second removed the parking's movement but raised the count 7.8% with a park no user's request at full load pays, and its range stayed at 0.55% (pull request #2618's first commit).

Now one php-http runs under callgrind with oha at full speed: 200 requests start it, `callgrind_control --dump` writes its counts, 3,000 more requests follow, and a second dump holds only their instructions. Start-up and compile are in the first dump. `--separate-callers=12` names each function by its callers, and the count leaves out every function whose name carries `Context>::park_internal`: what a tokio worker runs inside its wait for the next request. Whether the next request has arrived when a worker finishes one decides whether it waits, and a wait costs about 3,400 instructions where a request costs 37,000. Everything else counts, in whatever library it runs: tokio's wake of the request's task, mio's registration of its socket, `poll_fn`, the clock reads. The count is the median of 3 such runs.

An earlier form of this change left out every function named `tokio`, `mio::`, `poll_fn`, `Instant`, `Timespec`, `clock_gettime` or `__aarch64_`, which dropped request work with the wait. It ranged 0.15% and is replaced.

| engine | six counts (instructions per request) | range over the median |
|---|---|---|
| release | 38,694 / 38,804 / 38,655 / 38,728 / 38,693 / 38,773 | 149 (0.38%) |

Each invocation's own spread was 0.11% to 0.38%. Eight second dumps of one build, taken with caller names, ranged 107 instructions a request (0.26%) with the wait in the count and 103 (0.27%) without it, and eight taken without caller names ranged 346 (0.83%) with it: whether a worker waits varies between runs. The count is 38.7k, against 43.3k with the wait and the first dump's start-up difference in it, so a baseline counted by the old method is higher than this method's counts.
