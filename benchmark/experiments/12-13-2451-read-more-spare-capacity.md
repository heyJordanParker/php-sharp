# 12-13 #2451 read_more reads into the buffer's spare capacity, and the count is the median of 3

Base master 83f651e2651, Studio arm64, `sharp/docker/run` image, `benchmark/runtime.sh --built` with the changed script (the median of 3 pairs of 10,200 and 200 requests, over 10,000), three invocations each, master's `php-http` then the branch's alternating.

| engine, `php-http` | master, 3 invocations | branch, 3 invocations |
|---|---|---|
| the suites' debug engine, `cargo build` | 828,588, 828,628, 829,061 | 123,200, 120,971, 121,858 |
| the shipped engine, `cargo build --release` | 44,295, 45,537, 45,418 | 44,057, 44,098, 44,236 |

Medians: debug 828,628 -> 121,858 (-85.3%), release 45,418 -> 44,098 (-1,320, -2.9%). The spread of master's three release invocations is 1,242 (2.7% of the median), the branch's 179 (0.4%). In the debug build `buffer.resize(16 KiB, 0)` is a byte loop, in release a memset. Each invocation's own spread, the 3 pairs' range over their median: debug master 0.04 to 0.07%, branch 0.10 to 1.33%, release master 1.04 to 1.54%, branch 0.25 to 2.57%.

`benchmark/runtime/axum/count.sh`, changed: `axum instructions_per_request=14079 spread=0.02%`.

`benchmark/runtime.sh <image>` on ghcr.io/heyjordanparker/php-sharp:0.13.397: `instructions_per_request=45032 spread=0.96%`.
