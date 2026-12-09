# The dev profile's third-party crates built without debug assertions (#1800): kept

The Mac Studio's `php-sharp-linux` image at `origin/master` cbcc4a1e7bc, before and after `debug-assertions = false` on `[profile.dev.package."*"]` and `debug-embed` on the workspace's `rust-embed`.

`valgrind --tool=callgrind --threads 1` of one compile of `machine`, the largest examples project of shard 1/2, on a fresh copy after a warming compile of another, on the debug mago built with its symbols kept (`strip = "none"`): 2,653,737,555 instructions before and 2,339,083,025 after (-314,654,530, -11.86%).

`sharp/bin/build-mago --quiet` at 6 jobs, CPU-seconds as bash's `times` reports user plus system, the debug build before and after:

| build | CPU-seconds |
|---|---|
| before, third-party crates installed from their package | 712.9 |
| after, the third-party crates' package built | 995.0, of it 320.0 the package build, so 675.0 without it |

The package builds once a recipe and installs on every later build. A first build before, after the tree moved to this master, took 963.3 with the package installed.

`php benchmark/speed.php <mago> --project /Volumes/PHPSharpScratch/frozen` on the test-run mago, before and after: 792 laws, cold compile 1,616,387 and 1,616,390 thousand heartbeats, no-change compile 842,453,975 and 842,641,625 instructions (+187,650, +0.022%), edit of `app/Module.sharp` 11,997,740,639 and 11,997,084,595 instructions (-656,044, -0.005%), edit to feedback 5.10 and 9.90 s (load averages 1.43 and 5.91).
