# What a limit does

A task, a step and a test have one rule: past the limit, it is ended and fails. A task or a step that gives no limit has none, and a test has 60 seconds, as today.

## A task

It is ended with each program it started, and `sharp task` exits 1:

```text
error: rehearse was ended at its limit of 30.0s.
                           all cores   slowest core   waits    time
release, on 8 cores           239.9s          38.9s    2.8s   41.7s
  assets                       41.3s           9.6s    2.1s   11.7s
  rehearse                    198.6s          29.3s    0.7s   30.0s   of 30.0s, ended
```

## A step

A step past its limit is ended too. Its next loop turn, call or wait throws a `TimeoutException` that names the step and the limit, so its `using` and `finally` run. A program that doesn't catch it exits 1, and a web request answers 500.

## When

**A limit** is compared with the time so far, 40 times a second, so a busy computer ends nothing. A wait that only the clock can count is judged when it is over and `addWork` was called. One that never ends is stopped after ten times the limit.

## The checks

- A task that loops past its limit of 2 seconds is ended with the programs it started, exits 1, and the task after it doesn't run. A step that does so throws, and its `finally` ran.
- A task with 1 second of work and a limit of 2 passes beside those busy programs.
- A test that loops, one that waits forever and one that asks a dead server again and again are each ended at the limit.
