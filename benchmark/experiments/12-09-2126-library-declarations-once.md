# The standard library's declarations hashed once a codex, not on each `declarations_name` (#2126): kept

The Mac Studio's `php-sharp-linux` image, the Linux test-run mago of 6882f224724 (cut 5, PR #2228's head) before and of the change after, c2ks's edit at `--threads 1`.

| c2ks's edit, cachegrind (`php benchmark/speed.php <mago>`, SPEED's counter) | before | after |
|---|---|---|
| run 1 | 1,295,087,962 | 1,294,232,493 |
| run 2 | 1,294,983,434 | 1,294,452,777 |
| run 3 | 1,295,218,172 | 1,294,356,089 |
| mean | 1,295,096,523 | 1,294,347,120 (-749,403, -0.058%) |

Under callgrind the same edit retires 1,292,395,722 and 1,291,120,463 instructions (-1,275,259). `declarations_name`'s inclusive row is 348,365,306 before and 347,356,454 after (-1,008,852), its `'2` row 13,145,306 and 12,612,715, and `library_declarations`' one `OnceLock` initialize is 670,332 after.

`php benchmark/speed.php <mago> --project /Volumes/PHPSharpScratch/frozen`, before and after: 792 laws, cold compile 1,616,383 and 1,616,385 thousand heartbeats, no-change compile 843,505,269 and 842,514,577 instructions (-990,692), edit of `app/Module.sharp` 12,012,070,013 and 12,011,832,888 instructions (-237,125), edit to feedback 5.71 and 4.58 s (load averages 2.56 and 1.70).
