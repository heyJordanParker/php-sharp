# MAC_TESTS on the test-run mago (#1800): dropped

The Mac Studio's native macOS, 6 jobs, the lane's tree on `origin/master` 4f95a8b899f merged with `origin/issue/2138` (c6878c0b24f), CPU-seconds as bash's `times` reports user plus system. The state is MAC_TESTS's: `sharp/bin/build-mago --engine --debug`, then `sharp/bin/build-mago --quiet`, with `MAGO_ENGINE` set to the tree's `sharp/build/darwin-arm64/install`.

| command | debug mago | test-run mago |
|---|---|---|
| `sharp/bin/test --no-build [--test-run] --examples --shard 1/2` | 167.6 | 68.8 |
| `--examples --shard 2/2` | 159.4 | 63.1 |
| `sharp/bin/test --no-build [--test-run] Zend/tests/sharp` | 221.8 | 151.8 |
| the three parts | 548.7 | 283.7 |
| `sharp/bin/build-mago --test-run --quiet`, third-party crates installed from their package | | 931.2 |
| the three parts and the build | 548.7 | 1,214.9 |

The parts fall 265.0 CPU-seconds on the test-run mago, and its build costs 931.2, so the Mac spends 666.2 CPU-seconds more with the test-run mago than without it. The design's rule keeps the change only when the build and the parts on the test-run mago cost less than the parts on the debug mago, so it is dropped, and `.github/workflows/sharp.yml` is unchanged.

`valgrind --tool=callgrind --threads 1` of one warm compile of `machine`, the largest examples project of shard 1/2, in the `php-sharp-linux` image at `origin/master` 4f95a8b899f: 2,705,531,607 instructions on the debug mago and 546,260,873 on the test-run mago, 4.95 times as many. The CPU-seconds above were measured on the lane's tree at 4f95a8b899f merged with `origin/issue/2138` (c6878c0b24f), whose `objects_format=6` landed in master as c14d7a73bb1 and changes no step this table times.
