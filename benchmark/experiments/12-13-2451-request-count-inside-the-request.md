# 12-13 #2451 `runtime.sh --built` counts the instructions of 3,000 requests from one process's second dump

Base master ac9b020044c (the engines and php-http built there), Studio arm64, `benchmark/runtime.sh --built` in the `php-sharp-linux` image through `sharp/docker/run`, oha at full speed on one connection.

Before, a count was the median of 3 pairs of cachegrind runs, 3,200 requests less 200, over 3,000. On the release engine (`sharp/bin/build-mago --engine`, `php-http --release`) six invocations of one build counted 43,262 / 43,379 / 43,665 / 43,572 / 43,172 / 43,314, a range of 493 (1.14% of the median).

Cachegrind's per-function counts of nine runs of each size ranked the run-to-run movement. In the 3,200-request runs it was tokio's scheduler and timer functions, `_int_malloc`, `Readiness::poll`, `Timespec::sub_timespec`, `Sleep::poll` and `Timeout::poll`: the work a worker does each time it parks, which depends on whether the next request had arrived. In the 200-request runs it was start-up and compile (`lex_scan`, `zendparse`, `sharp_translate`, `sharp_check`), 673k instructions between runs, 224 a request once subtracted. Oha at 200 requests a second removed the parking's movement but raised the count 7.8% with a park no user's request at full load pays, and its range stayed at 0.55% (pull request #2618's first commit).

Now one php-http runs under callgrind with oha at full speed: 200 requests start it, `callgrind_control --dump` writes its counts, 3,000 more requests follow, and a second dump holds only their instructions. Start-up and compile are in the first dump. The second dump's functions count but tokio's, mio's, the clock's (`Timespec`, `Instant`, `clock_gettime`) and the atomics' helpers (`__aarch64_*`), the workers parking and the timer wheel turning. The count is the median of 3 such runs.

| engine | six counts (instructions per request) | range over the median |
|---|---|---|
| release | 37,205 / 37,253 / 37,261 / 37,249 / 37,223 / 37,234 | 56 (0.15%) |
| debug, as CI counts | 107,615 / 107,599 / 107,652 / 107,533 / 107,565 / 107,605 | 119 (0.11%) |

Each invocation's own spread was 0.02% to 0.26% on the release engine and 0.11% to 0.18% on the debug one. The count is lower than before (37.2k against 43.3k on the release engine) because it leaves out the parking, so a baseline counted by the old method is higher than this method's counts.
