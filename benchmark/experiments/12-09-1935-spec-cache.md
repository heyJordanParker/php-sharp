# The law runner's import leaves the specialization cache empty (#1935): kept

The Mac Studio's `php-sharp-linux` image at `origin/master` 92db6f3b0e1, `LEAN_NUM_THREADS=1` under `valgrind --tool=callgrind`, instructions retired.

| one check-less import of | before | after | change |
|---|---|---|---|
| `Sharp.Lean.Law`, a driver that calls the runner's import | 833,962,420 | 729,672,801 | -12.5% |
| `Sharp.Lean.Proof`, the same driver | 1,351,184,214 | 1,087,506,893 | -19.5% |
| `Sharp.Lean.Law`, the runner on a one-check request | 836,837,682 | 730,712,968 | -12.7% |
| `Sharp.Lean.Proof`, the runner on a one-check request | 1,355,502,709 | 1,088,889,687 | -19.7% |

Part 11 counted 842,640,524 and 1,360,470,870 for the same two imports with a driver that runs every extension. The driver's before is Lean's own import, `importModules ... (loadExts := true)`, as `Runner.lean` called it.

The second runner of `a_law_formats_an_instant_as_its_utc_text`, whose search compiles a law, counted 36,523,880,572 before and 36,258,847,833 after (-0.73%), and its answer is equal without milliseconds, its heartbeats among them (100,341). Its first runner counted 48,532,455,443 and 48,416,454,347 (-0.24%), also equal (146,755 heartbeats).

A first version that ended at the loop counted 896,595,354 (`Sharp.Lean.Law`) and 1,336,414,541 (`Sharp.Lean.Proof`) in the runner, 59 and 19 million above before, while its driver counted 740,649,198 and 1,102,472,278: the extension states the loop builds were not persistent, so the checks' threads counted their references atomically. Lean's own import ends by giving the realization context the environment with its states and marking it persistent. The runner now does both, and the table counts that version.

One check-less `Sharp.Lean.Proof` import, wall time of one run each on the shared machine: 1.398 s before, 1.277 s after.

`php benchmark/speed.php <test-run mago>`, no `--project`, in run order. Each count rises from one run to the next whichever build ran, so the first run of each is the pair:

| run | build | edit instructions | peak RSS bytes | corpus heartbeats (thousands) | c2ks s | laws s |
|---|---|---|---|---|---|---|
| 1 | master | 1,319,399,277 | 447,741,952 | 269,981 | 39.3 | 9.4 |
| 2 | change | 1,319,667,237 | 449,524,531 | 269,980 | 45.6 | 11.2 |
| 3 | change | 1,319,716,518 | 451,307,110 | 269,983 | 41.5 | 12.1 |
| 4 | change | 1,320,067,310 | 449,419,674 | 269,981 | 44.0 | 12.3 |
| 5 | master | 1,321,395,417 | 449,734,246 | 269,982 | 38.7 | 9.3 |
| 6 | master | 1,322,903,196 | 447,637,094 | 269,980 | 35.3 | 9.2 |
| 7 | master | 1,323,991,631 | 447,741,952 | 269,982 | 37.2 | 11.0 |
| 8 | change | 1,325,118,858 | 449,419,674 | 269,982 | 46.9 | 11.0 |
| 9 | change | 1,325,821,913 | 447,322,522 | 269,980 | 39.6 | 10.9 |
| 10 | change | 1,326,168,368 | 449,419,674 | 269,982 | 40.4 | 11.4 |

The first pair differs by +0.020% in the edit's instructions, inside the 0.1% bar, by +0.40% in peak memory, inside MEMORY_GROWTH's 1.3%, and by -1 thousand heartbeats. The laws phase's wall time is 10.9 to 12.3 s on the change and 9.2 to 11.0 s on master, and the machine's load average was 12.7 after run 4, 4.9 to 6.0 before runs 5 to 7 and 6.8 to 11.0 before runs 8 to 10. Nothing compares wall time.

`a_law_formats_an_instant_as_its_utc_text` passes.
