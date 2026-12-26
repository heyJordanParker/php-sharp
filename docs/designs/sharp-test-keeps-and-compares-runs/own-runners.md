# PHP#'s own test runners stop reading the clock

PHP#'s `.phpt` tests stay until PHP's engine is gone, and `own-tests-in-php-sharp/design.md` moves them to `sharp test`. Two runners end a slow one by the clock today, so a correct change fails when the machine is busy.

```diff
- sharp/bin/test   ends a test after 120 clock seconds
+ sharp/bin/test   ends a test after 120 seconds of work
- sharp/bin/phpt   ends a test after 20 clock seconds
+ sharp/bin/phpt   ends a test after 20 seconds of work
+ both             end a test that waits forever after 10 minutes on the clock
```

- **Work is counted by the system:** `ulimit -t`, which each program a test starts inherits. On a busy Mac it ended a loop of 2 seconds of work after 3.1 on the clock.
- **The 10 minutes** are there for a test that waits forever, because the system has no limit on waiting. A test with 60 seconds of work fails by them only on a machine ten times too busy.
- **`sharp/baseline/seconds`,** which spreads the tests over CI's machines, is measured again in seconds of work.

**Done when:** with the machine fully loaded, a `.phpt` test of 1 second of work passes on both runners. A loop, and a test that waits forever, are ended and named.
