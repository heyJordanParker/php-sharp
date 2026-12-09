# mago-syntax at opt-level 1 in the dev profile (#1935): dropped

The Mac Studio's `php-sharp-linux` image, 6 jobs, on 92e10967b1f (`mago-codex`, `mago-analyzer` and `mago-word` at 1), CPU-seconds as bash's `times` reports user plus system. The before counts are cut 6's (12-09-1935-word-level-1.md).

| | before | with mago-syntax at 1 |
|---|---|---|
| `sharp/bin/build-mago --quiet` from an empty `debug` folder, whole | 901.4 | 1,032.6 |
| the third-party crates' build inside it (package notice) | 311 | 314 |
| the build without it | 590.4 | 718.6 |
| `sharp/bin/test --mago --no-build --shard 1/3` | 79.2 | 79.7 |
| shard 2/3 | 309.1 | 300.5 |
| shard 3/3 | 354.8 | 345.2 |
| the three shards | 743.1 | 725.4 |
| build and shards | 1,333.5 | 1,444.0 |

The build rises 128.2 CPU-seconds and the shards fall 17.7, so build and shards together rise 110.5. The change is dropped, and `sharp/mago/Cargo.toml` keeps no override for the crate. The test-run profile inherits release, so no SPEED count was run.
