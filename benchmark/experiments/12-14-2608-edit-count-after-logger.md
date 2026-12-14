# 12-14 #2608 the edit's count after Logger (PR #2588)

Studio arm64, `benchmark/speed.php <mago> --project <frozen> --scenarios edit` in the `php-sharp-linux` image through `sharp/docker/run`, each mago built from its commit's tree with its own `sharp/composer`.

| commit | edit instructions |
|---|---|
| 50c846cec5d (before Logger) | 7,983,362,178 |
| 424e14df808 (Logger merged) | 7,986,732,674 (+3,370,496, 0.042%) |
| master 0c44db69db7 | 7,986,164,265 |
| master with the cut | 7,985,858,760 (-305,505, 0.004%) |

Functions whose count grew between the two commits, from callgrind runs of the same edit (`speed.php` with its cachegrind swapped for callgrind, own awk sum of each function's exclusive cost, 1,222,169 instructions more in total):

- `hashbrown::raw::RawTable<((Word, Word), (FileId, u64))>::reserve_rehash`: +510,255 (226,943 to 737,198). That is the map `IncrementalAnalysisService` builds from each file's declarations.
- `mi_heap_malloc_aligned_at'2` +843,804, `mi_heap_malloc_zero_aligned_at_generic'2` +473,893, `mi_malloc_aligned'2` +296,457: the allocator work the map's growth drives.
- `bcmp` +220,284, `Path::components` next +67,764, `memcpy` +63,974, `Word` deserialize +56,675, `Path` hash +53,207: the work of the library's added files, which the compile restores from the cache for every save.

Logger adds files to the library, so the map holds more declarations and grows through more rehashes. The cut counts the declarations first and builds the map with room for them, so it grows once. It recovers 305,505 of the 3,370,496 instructions: the rest is the restore of the added files' cache, which a save outside them still reads.
