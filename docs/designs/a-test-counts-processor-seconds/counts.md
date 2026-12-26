# How each step is counted

**One rule:** the clock, less the time in which the step could run, is its waits. What it could run is its work, plus its time in line for a core. The system keeps both:

- **Linux:** `/proc/<process>/task/<thread>/schedstat`, for each thread.
- **macOS:** `proc_pid_rusage`, with `ri_runnable_time`, for each process. When several threads of one process can run, `sharp` looks at it 40 times a second, as [looks.md](looks.md) tries.

Steps on one thread, in seconds. The Mac had 12 cores at a load of 135, and Linux had 96 busy programs on 32:

```text
                               macOS                   Linux
                         clock  work  waits      clock  work  waits
work 1                   11.93  1.00   0.01       5.36  1.00   0.00
sleep 2                   2.00  0.00   1.99       2.00  0.00   2.00
200 x work 2 ms, sleep 5  7.68  0.40   1.19       1.59  0.40   1.01
work 0.5, sleep 1        13.91  0.50   1.00       2.13  0.50   1.00
```

A sleep of 5 ms lasts longer than 5 on a Mac, so 1.19 is right there.

## By kind

- **Threads:** each thread's own numbers, read when a step starts and ends. The one with the most work plus waits is the slowest core.
- **Calls with `async` on one thread:** the runtime knows which step's call runs, and which wait. Its work goes to that step, and a wait is shared evenly by the steps that wait then.
- **A program it starts:** the system's count for it and all it started. A PHP# program hands its own steps back.
- **PostgreSQL on this computer:** its process for the connection is counted like a program the step started.
- **MySQL, a server elsewhere or in a container on a Mac:** the clock, as waits. One MySQL process answers every connection, so its work can't be split.
- **A lock:** no work, and its wait.
- **Work in another service, such as Docker's image build:** the step reads that service's own count, and gives it to `addWork`.

## Not tried yet

- The even share of a wait between steps side by side, in PHP#'s runtime. The build tries this first.
