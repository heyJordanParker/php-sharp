# What a limit does

A task, a step and a test have one rule: at the limit, it is ended and fails. A task or a step that gives no limit has none, and a test has 60 seconds, as today.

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

At its limit, each program, call and query it started is ended first, so none writes on. Then its next loop turn, call or wait throws a `TimeoutException` that names the step and the limit, and its `using` and `finally` run. A program that doesn't catch it exits 101, and a web request answers 500.

## When

The time so far is compared with the limit 40 times a second. Time in line for a busy core counts nowhere.

A wait for a server that doesn't tell its own work is counted by the clock, and ends at the limit like any other. A test has that rule today. A step that waits for such a service, as for an image build, calls `addWork` while the service works, and that work leaves its waits.

## A step that is already too slow

No limit rises. A project moves to this table once each of its steps fits its limit. The project that times its steps by hand has two that don't: reading production's rows, and loading the homepages. Its own table shows both against their limits until their speed work is done, and its releases go on.

## The checks

- A task that loops past its limit of 2 seconds is ended with the programs it started, exits 1, and the task after it doesn't run. A step that does so throws, its `finally` ran, and the program it started is gone.
- A task with 1 second of work and a limit of 2 passes beside those busy programs.
- A test that loops, one that waits forever and one that asks a dead server again and again are each ended at the limit.
- A step with a limit of 3 seconds that calls a dead API is ended at 3.
