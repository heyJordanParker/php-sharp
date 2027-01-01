# list.parallel(): Evidence

| Claim | Input | Observed |
| --- | --- | --- |
| The change passes CI | run 51213785654 on 7946e8526c3 | success |
| `parallel()` gives `map`'s and `filter`'s lists | `Zend/tests/sharp/ParallelList`, macOS debug ZTS | 6 of 6 passed |
| The analyzer refuses what the design names | analyzer `parallel_` and stub tests | 25 of 25 passed |
| Function JIT on Linux arm64 runs threads | `parallel_map.phpt`, 6 runs | 6 of 6 passed |
| The spec's `collection-parallel` example compiles | its `sharp/bin/spec --projects` project | exit 0 |

The first run's x86_64 function JIT failure (run 51172641666) was not reproduced, so its cause is not proven.

Not run: the eight `Done when` lines of `docs/designs/list-parallel/design.md`, which are measured on the published release.
