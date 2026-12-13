# 12-13 #2451 a count is the median of 3 pairs of 3,200 and 200 requests

Base master 4b10537496e, Studio arm64, `benchmark/runtime.sh --built` with the branch's `php-http` on the debug engine, whole run including the project's compile, 2 runs per size:

| requests in the long run | seconds | spread |
|---|---|---|
| 1,200 | 27, 33 | 3.90%, 3.25% |
| 3,200 | 29, 34 | 1.22%, 1.26% |
| 10,200 | 58, 60 | 1.00%, 1.11% |

3,200 gives the spread of 10,200 in the time of 1,200.
