# 12-13 #2411 the prune keeps one incremental session per crate folder

Base master 83f651e2651. Studio, speed lane, `sharp/docker/run sharp/bin/build-mago --test-run`, `taskpolicy -c utility`.

| | before | after |
|---|---|---|
| `sharp/build/linux-aarch64/mago/test-run/incremental` | 5056 MiB | 2658 MiB |
| rebuild after a one-line edit in `crates/analyzer/src/lib.rs` | | 26.8 s |

Each crate folder held its last two sessions, and 2570 MiB of the speed lane's 5055 and 3545 MiB of the laws lane's 7679 were the older one. A build loads the newest, and rustc deletes the older at the start of that crate's next build.
