# The codex's translations shared, not copied, on each edit (#2126): kept

The Mac Studio's `php-sharp-linux` image, the Linux test-run mago of origin/master 587bf5f7802 before and of the change after, c2ks's edit at `--threads 1`.

| c2ks's edit, cachegrind (`php benchmark/speed.php <mago>`, SPEED's counter) | before | after |
|---|---|---|
| run 1 | 1,297,159,357 | 1,295,211,120 |
| run 2 | 1,297,457,482 | 1,294,937,055 |
| run 3 | 1,297,405,415 | 1,295,074,398 |
| mean | 1,297,340,751 | 1,295,074,191 (-2,266,560, -0.175%) |

Under callgrind the same edit retires 1,294,514,786 and 1,292,302,177 instructions (-2,212,609). The row of the translations' clone, `Vec<Translation>::spec_extend` under `codex_translations`, is 1,700,631 before, and `Vec<Arc<Translation>>::spec_extend` is 9,874 after.

`php benchmark/speed.php <mago> --project /Volumes/PHPSharpScratch/frozen`, before and after: 792 laws, cold compile 1,616,388 and 1,616,388 thousand heartbeats, no-change compile 842,584,892 and 842,574,648 instructions, edit of `app/Module.sharp` 12,014,857,492 and 12,012,266,928 instructions (-2,590,564), edit to feedback 5.81 and 5.75 s.

Cut 4's line, codex entries decoded in place (#2126, comment 7552833573): dropped. `LibraryCodex::decode` fell 0.4%, from 29,571,580 to 29,446,350 instructions, c2ks's edit rose from 1,294,387,833 to 1,295,623,666, and `Routes.sharp`'s rise on it grew from +1,253,981 to +1,513,482.
