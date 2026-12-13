# 12-13 #2592 the Map's hot functions carry no stack canary

Base master 60686a4ab99, Studio arm64, the release engine `sharp/bin/build-mago --engine` builds, callgrind, `mapGetAndPut` no JIT as `sharp/bin/bench --release` counts it (1M turns less none), 3 counts of each variant. Each variant compiles ext/sharp's `sharp.c` and `sharp_table.c` with the engine's compile line less the named flags, and links the engine's `bin/php` from the engine's other objects.

| variant | counts | share of the 127,000,000 |
|---|---|---|
| the engine's flags | 1,068,990,521 / 1,068,990,129 / 1,068,992,990 | |
| less `-fstack-protector-strong`, both files | 941,994,716 / 941,994,948 / 941,996,605 | 127,000,000, all of it |
| less `-fstack-protector-strong`, `sharp.c` only | 1,055,990,954 / 1,055,992,175 / 1,055,992,773 | 13,000,000 |
| less `-fpic -fpie`, both files | 1,069,989,558 / 1,069,992,907 / 1,069,993,358 | none |
| less `-D_LARGEFILE_SOURCE -D_FILE_OFFSET_BITS=64`, both files | 1,072,991,420 / 1,072,989,983 / 1,072,991,078 | none |
| the old release build's flags (`-O2` alone) | 941,994,945 / 941,995,632 / 941,991,666 | 127,000,000 |

So `-fstack-protector-strong` is the whole 127,000,000, 114,000,000 of it in `sharp_table.c`. The functions of a Map's lookup that carried a canary were `sharp_equal`, `sharp_hash`, `sharp_table_search`, `sharp_table_find` and `sharp_table_put`: each took the address of a local, an out-parameter for a hash, a bucket's index or an equality, and the flag protects every function that does.

The change makes those functions return their result, so no local has its address taken, and moves the code that needs one into functions of their own that the hot path doesn't enter. `objdump` of `sharp_table.o` lists a canary now only in `sharp_equal_composite`, `sharp_hash_composite`, `sharp_equality_takes`, `sharp_object_equality`, `sharp_class_equalities_of`, `sharp_table_release` and `sharp_table_replace`.

| | counts |
|---|---|
| `mapGetAndPut`, the change, the engine's flags | 941,990,892 / 941,992,499 / 941,994,906 |
| `plainMethodCall`, the change | 282,000,218 / 282,000,835 / 281,997,699 (old engine: 281,998,210) |

A request, `benchmark/runtime/Plaintext.sharp` on `php-http` built `--release` against that engine, one oha connection, callgrind, a count is 3,200 requests less 200 over 3,000:

| | counts |
|---|---|
| master's table | 40,560 / 40,468 / 40,555 |
| the change | 40,993 / 39,343 / 39,348 |

The median falls 1,207 instructions, 3.0%. The change's first count is 4.2% over its other two, from the 200-request run's start-up.
