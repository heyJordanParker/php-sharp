# 12-13 #2568 `sharp/bin/build --linux --release` runs `sharp/bin/build-mago --engine`

Base master abd7920e52d, Studio arm64 (load 7 to 10), a fresh `sharp/bin/build --linux --release --clean` is the engine folder emptied, the `-engine-deps` packages kept.

| run | what the packages held | wall s | CPU-s |
|---|---|---|---|
| 1 | no release objects packages: it compiled the engine's objects and packed them | 207.7 | 606.5 |
| 2 | every package | 46.0 | 33.4 |
| 3 | every package | 39.8 | 28.8 |

The old `--release` was 285 s and 722 CPU-s. CI's BUILD_LINUX packs the packages once per configure and source folder, so a checkout installs them as runs 2 and 3 do.

`sharp/bin/bench --release mapGetAndPut plainMethodCall`, instructions of 1M turns less none, no JIT, function JIT, tracing JIT:

| row | master's old release engine | the engine `build-mago --engine` builds |
|---|---|---|
| mapGetAndPut | 941,996,437 / 721,992,551 / 699,952,164 | 1,069,247,414 / 849,995,834 / 827,964,075 |
| plainMethodCall | 281,998,210 / 174,999,286 / 84,297,905 | 281,999,159 / 175,004,052 / 84,320,535 |

The new engine's three counts of mapGetAndPut no JIT differ by 0.07% (1,069,247,414, 1,069,993,078, 1,070,006,737). mapGetAndPut moves up 13.5%, 17.7% and 18.4%. plainMethodCall moves by under 0.03%.

The options the new engine takes from `sharp/docker/runtime/configure-options` and the old script lacked, which change what compiles: `CFLAGS` and `CPPFLAGS` of `-fstack-protector-strong -fpic -fpie -O2 -D_LARGEFILE_SOURCE -D_FILE_OFFSET_BITS=64`, and `LDFLAGS` of `-Wl,-O1 -pie`. Compiling the old engine's Zend and main folders with `-fstack-protector-strong` alone adds 15,000,000 instructions of the 127,000,000, and `-fpic -fpie` and a `-pie` link add none. The rest sits in ext/sharp's own functions: `sharp_equal` is 72,000,000 in the old engine and 100,000,000 in the new one, `sharp_table_put` 201,000,000 and 220,000,000, `sharp_hash` 54,000,000 and 66,000,000. `sharp_equal` is 0x550 bytes in the new `bin/php` with a stack canary in its prologue, and 0x514 bytes without one in the old. I did not isolate the remaining 112,000,000 to one option.
