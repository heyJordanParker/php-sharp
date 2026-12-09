# MAC_TESTS on the test-run mago (#1800): dropped

The Mac Studio's native macOS, 6 jobs, the lane's tree on `origin/master` 38c49b6ea7c, CPU-seconds as bash's `times` reports user plus system. The state is MAC_TESTS's: `sharp/bin/build-mago --engine --debug`, then `sharp/bin/build-mago --quiet`, with `MAGO_ENGINE` set to the tree's `sharp/build/darwin-arm64/install`, from empty `debug` and `test-run` folders.

| command | debug mago | test-run mago |
|---|---|---|
| `sharp/bin/test --no-build [--test-run] --examples --shard 1/2` | 147.4 | 70.3 |
| `--examples --shard 2/2` | 146.9 | 61.5 |
| `sharp/bin/test --no-build [--test-run] Zend/tests/sharp` | 201.5 | 153.2 |
| the three parts | 495.8 | 285.0 |
| `sharp/bin/build-mago --test-run --quiet` | | 1,169.7, of it 254 the third-party crates' package build (`package build` notice), so 915.7 without it |
| the three parts and the build without the package | 495.8 | 1,200.7 |

The parts fall 210.8 CPU-seconds on the test-run mago, and its build costs 915.7 without the third-party crates' package, so the Mac spends 704.9 CPU-seconds more with the test-run mago than without it. The design's rule keeps the change only when the build and the parts on the test-run mago cost less than the parts on the debug mago, so it is dropped, and `.github/workflows/sharp.yml` is unchanged. An earlier run at 4f95a8b899f merged with `origin/issue/2138`, before `mago-analyzer` and `mago-word` built at 1, gave parts of 548.7 and 283.7 and a build of 931.2, the same result.

`valgrind --tool=callgrind --threads 1` of one warm compile of `machine`, the largest examples project of shard 1/2, in the `php-sharp-linux` image at `origin/master` 4f95a8b899f: 2,705,531,607 instructions on the debug mago and 546,260,873 on the test-run mago, 4.95 times as many.
