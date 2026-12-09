# mago-sharp-bridge at opt-level 1 in the dev profile (#1935): dropped

The Mac Studio's `php-sharp-linux` image, 6 jobs, on d3dec7a5d3b (`mago-codex` and `mago-analyzer` at 1), CPU-seconds as bash's `times` reports user plus system. The before counts are cut 4's (12-09-1935-analyzer-level-1.md).

| | before | with mago-sharp-bridge at 1 |
|---|---|---|
| `sharp/bin/build-mago --quiet` from an empty `debug` folder, whole | 897.4 | 1,027.9 |
| the third-party crates' build inside it (package notice) | 326 | 341 |
| the build without it | 571.4 | 686.9 |
| `sharp/bin/test --mago --no-build --shard 1/3` | 88.0 | 95.1 |
| shard 2/3 | 318.3 | 294.7 |
| shard 3/3 | 357.2 | 320.2 |
| the three shards | 763.5 | 710.0 |
| build and shards | 1,334.9 | 1,396.9 |

The build rises 115.5 CPU-seconds and the shards fall 53.5, so build and shards together rise 62.0. The change is dropped, and `sharp/mago/Cargo.toml` keeps no override for the crate. The test-run profile inherits release, so no SPEED count was run.
