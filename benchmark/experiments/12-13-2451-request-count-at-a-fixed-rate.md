# 12-13 #2451 `runtime.sh --built` counts a request with oha at 200 requests a second

Base master ac9b020044c, Studio arm64, release engine (`sharp/bin/build-mago --engine`) with `php-http --release` against it, one install, `benchmark/runtime.sh --built`, in the `php-sharp-linux` image.

Cachegrind's per-function counts of nine runs of the 3,200-request and nine of the 200-request invocation, oha at full speed, ranked the functions by their range between runs. The largest ranges of the 3,200 runs were tokio's worker `Context::run` (337k instructions), `_int_malloc` (266k), `Readiness::poll` (263k), `Timespec::sub_timespec` (193k), `Sleep::poll` (183k), the timer driver's `park_internal` (174k), `Wheel::next_expiration` (154k), `run_task` (149k) and `Timeout::poll` (139k): the scheduler and timer work a worker does each time it parks. With one connection and oha at full speed, whether the next request has arrived as php-http finishes one changes how often it parks.

`oha -q 200` sends the requests 5 ms apart, so php-http parks once before every request.

| | counts | range over the median |
|---|---|---|
| oha at full speed, 6 invocations | 43,262 / 43,379 / 43,665 / 43,572 / 43,172 / 43,314 | 493 (1.14%) |
| oha at 200 requests a second, 7 invocations | 46,603 / 46,750 / 46,743 / 46,725 / 46,857 / 46,858 / 46,796 | 255 (0.55%) |

Each invocation's own spread went from 1.22% to 3.30% at full speed to 0.07% to 1.47% at 200 a second. The count rises by 3,400 (7.8%) because each request now pays its park, so a count at this rate compares none against one at full speed: the platform the count prints names the rate.

The functions with the largest ranges at 200 a second are the allocator's (`_int_malloc` 353k, `_int_free_maybe_consolidate` 143k, `unlink_chunk` 132k over the 3,200 runs) and the engine's start-up compile (`sharp_translate`, `sharp_check`, `lex_scan`, over the 200 runs). `MALLOC_ARENA_MAX=1` moved neither: its two invocations counted 46,810 and 46,733, and its spread reached 1.65%.
