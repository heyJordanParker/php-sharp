# mago-analyzer at opt-level 1 in the dev profile (#1935): kept

The Mac Studio's `php-sharp-linux` image, 6 jobs, `origin/master` ef30f51556d, CPU-seconds as bash's `times` reports user plus system.

| | master (mago-codex at 1) | with mago-analyzer at 1 |
|---|---|---|
| `sharp/bin/build-mago --quiet` from an empty `debug` folder, whole | 858.1 | 897.4 |
| the third-party crates' build inside it (package notice) | 322 | 326 |
| the build without it | 536.1 | 571.4 |
| `sharp/bin/test --mago --no-build --shard 1/3` | 104.2 | 88.0 |
| shard 2/3 | 313.6 | 318.3 |
| shard 3/3 | 419.0 | 357.2 |
| the three shards | 836.8 | 763.5 |
| build and shards | 1,372.9 | 1,334.9 |

The build and the shards fall 38.0 CPU-seconds, so the change is kept. Each test slice fails the same orchestrator and database tests on the Studio before and after.

`php benchmark/speed.php <test-run mago> --project /Volumes/PHPSharpScratch/frozen`, before and after: 792 laws, no-change compile 842,524,265 and 842,524,009 instructions, edit of `app/Module.sharp` 12,015,070,272 and 12,015,043,586 instructions, cold compile 1,616,385 and 1,616,380 thousand heartbeats. The test-run profile inherits release, so the dev override leaves its binary's code unchanged.
