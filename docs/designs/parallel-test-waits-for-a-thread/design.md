# The test of `list.parallel()` waits for a second thread

## Problem

PHP#'s builders lose the nightly AddressSanitizer check of the engine, because one test fails by chance and stops the run. In the function JIT mode, `Zend/tests/sharp/ParallelList/parallel_map.phpt` printed `bool(false)` for "more than one thread did the work". Every value was right, and AddressSanitizer reported nothing. It failed on the first night after `list.parallel()` came to `master`.

**Source:** [the nightly run on 0.24.140](https://github.com/heyJordanParker/php-sharp/actions/runs/51308118228).

**Root cause:** the caller runs items itself until the first pool thread has opened its interpreter, as `ext/sharp/sharp_pool.c` does on purpose. The test gives it a fixed 2,000 items. When the items end before a thread is up, the caller has done them all, which is correct and which the test calls a failure. `parallel_values.phpt` and `parallel_statics.phpt` ask the same of their fixed lists, so they can fail the same way. The JIT makes the items short, and AddressSanitizer and a busy machine make the thread's start long.

I ran the released 0.24.139 with the function JIT on two cores. Each pool thread started 400 ms late, through an app whose autoload file waits:

| Test | Threads on time | Each thread 400 ms late | One thread for the whole list |
| --- | --- | --- | --- |
| Today's, 2,000 items | passes | one thread, 3 of 3: fails | fails |
| This design's, from 2,000 items | passes at the first try | passes at the second try, in 1.0 s | never ends, so the runner's time limit fails it |
| This design's, from 100 items | passes at the first try | passes at the sixth try, in 2.5 s | never ends, the same |

This design's check also passed 100 of 100, from 500 items, with six busy loops on those two cores.

## Zend

`Zend/tests/sharp/ParallelList`. No code that ships changes.

### Capabilities

unchanged. The test keeps proving "A PHP# developer can run a list's map or filter on every core."

### Precedent

Go's `testing.B`, which runs a benchmark with a growing `b.N` until it has run long enough to say something.

### API changes

none.

### Depends on

unchanged.

## Overlaps

none.

## UX changes

none.

## Architecture

1. **One Precedent?** Yes.
2. **Does it still hold?** Yes. The pool stays rayon's.
3. **From first principles:** the pool promises right values always, and a second thread once the list outlasts a thread's start. So the test needs a list that outlasts it, on any machine.
4. **Does today's Architecture support that?** Yes. Only the test's fixed size works against it.
5. **One simple call?** No call changes.

One helper beside the tests, `onThreads.inc`, will double a list until a pool thread ran its last item. The caller always runs the first, so that also proves two threads:

```php
function onThreads(int $count, Closure $run): array
{
    do {
        $results = $run($count);
        $count *= 2;
    } while (end($results)[1] === zend_thread_id());

    return $results;
}
```

Each check that says where an item ran will use it, and starts at the size it has today:

- **`parallel_map.phpt`:** the first list.
- **`parallel_values.phpt`:** each `same` line but `generator`, whose items come from a function of the count. A generator can't be copied, so the caller always runs that list and its line keeps `threads one`.
- **`parallel_statics.phpt`:** both lists. Each try makes its own `Plan` objects. A second try finds the initial value of `Rates` already run by the caller, so only a run on time checks that a thread asks for it.

`parallel_limits.phpt` expects the caller to run the last item, which a late thread can't change.

On a machine that is on time each loop runs once, so the test costs what it costs today.

**Rejected:**

- **Two items that wait for each other.** I tried it with a named pipe. It hangs when the caller holds one of them, because a new thread waits for the caller before its first item.
- **A sleep, or a longer list.** Each is a guess about the slowest machine, and costs every run that time.
- **Drop the thread count.** A pool that ran every list on one thread would then pass.

## Verification

| Check | Expected |
| --- | --- |
| `parallel_map.phpt` in a project whose `.sharp/autoload.php` waits 400 ms, before the change | `bool(false)` on its second line |
| All three tests with each thread 400 ms late, after the change | pass |
| All three tests 200 times in the function JIT mode under AddressSanitizer, on 2 cores that other work keeps busy | 200 passes |
| All three tests with `sharp_pool_run` built to run every item on the caller | fail |

## Done when

The four checks above hold before the push to `master`.

## Revisions

1. First version.
2. Each run's own numbers for the helper.
3. The `generator` line keeps its fixed list, from Jarvis's review.
