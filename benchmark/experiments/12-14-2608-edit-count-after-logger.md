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

## The cut

`IncrementalAnalysisService::reads` built the declarations map from every file's signatures, the library's included, on every compile: 55,766 entries on the frozen project, of which the library's codex holds 1,522. Each file the library gained cost every save, and a map that grows past a power of two rehashes once more. Now:

- the map holds only the declarations of the files the library's codex doesn't hold (54,244 entries), is built with room for them, and fills with one `entry` lookup for each symbol in place of `contains_key` then `insert`;
- `IncrementalAnalysisService::declaration` finds a library declaration where the codex holds it, by the file the codex keeps for the name, as it is read, and a name both hold is the one the codebase keeps, else the one in the first file by id, as the build kept it.

A check built into the cut's mago compared `declaration` with the whole map built from every file's signatures, for each of the 55,766 symbols, on the frozen project's edit: 0 mismatches. The check is not in the commit.

| `benchmark/speed.php --project <frozen> --scenarios edit` | edit instructions |
|---|---|
| master 0c44db69db7 | 7,986,164,265 |
| the cut | 7,979,766,405 (-6,397,860, 0.080%) |

The rise Logger added there was 3,370,496. The cut falls by 6,397,860.

| `benchmark/speed.php` on c2ks | edit instructions |
|---|---|
| 50c846cec5d | 1,244,036,376 |
| 424e14df808 | 1,242,880,668 |
| master 0c44db69db7 | 1,243,019,787 |
| the cut | 1,242,812,327 (-207,460) |

On this arm64 Studio c2ks counts no Logger rise (424e14df808 is 1,155,708 under 50c846cec5d), and a callgrind of the same edit counts 1,241,519,110 and 1,240,669,043 on the two commits, so the 2,745,445 of SPEED's x86 run is not measurable here.
