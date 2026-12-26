# How each step is counted

**`all cores`** is the sum of the work of everything in the step. **`slowest core`** and **`waits`** are those of one core, the one with the most work plus waits, so together they are the time.

A step's **work** is the processor time its thread used. Its **waits** start when a call has to wait, and end when what it waited for is there. The time from then until a core is free counts nowhere.

## Who knows when a wait ends

- **The runtime's loop,** for a socket, a timer or a started program. It notes the moment and wakes the test. On macOS its thread is first in line for a core, with the system's policy for sound and video. On Linux a program may not ask for that, so the step's thread reads its own time in line, from `/proc/thread-self/schedstat`.
- **Whoever gives a lock back** notes the moment.
- **A PostgreSQL or MySQL** tells its own work and waits, below.

A step that never waits reads only its thread's work, so it costs 0.5 microseconds as before.

Eight threads of one process waited side by side, on a Mac with 12 cores at a load of 191, in milliseconds:

```text
                       noted by the loop              on the clock
                    median  90% under   most     median  90% under   most
a wait of  3 ms       3.02       3.02   3.21       3.68       9.67  78.67
a wait of 20 ms      20.02      20.03  20.20      20.96      27.76  45.51
```

A loop that is not first in line noted 3.07, 3.80 and 5.69. Steps on one thread on Linux, with 96 busy programs on 32 cores, in seconds:

```text
                         clock  work  waits
work 1                    5.36  1.00   0.00
sleep 2                   2.00  0.00   2.00
200 x work 2 ms, sleep 5  1.59  0.40   1.01
work 0.5, sleep 1         2.13  0.50   1.00
```

## A database's own numbers

**A server on this computer, installed:** the system's own count for the process that answers the connection, PostgreSQL's `pg_backend_pid()`. On a Mac at a load of 140, half a second of a server's work took 10.60 on the clock and counted 0.50 of work and 0.00 of waits. Its sleep of 1 counted 1.00 of waits. The server has to run as the same user, as Homebrew starts it.

**Anywhere else, such as in a container,** the connection asks the server before the step and after it. Both were in containers on Linux, beside 96 to 192 busy programs on 32 cores:

- **PostgreSQL:** `pg_read_file('/proc/self/schedstat', 0, 100)` gives its work and its time in line, in 0.2 to 0.6 ms. A query of 680 ms on the clock had worked 677 ms and stood in line for 3. `pg_sleep(1)` counted 0.5 ms of work. The login needs the role `pg_read_server_files`.
- **MySQL:** `performance_schema` gives each query's `CPU_TIME`, and each wait of the connection. A query of 3.29 s had worked 3.26 and waited 0.00. `sleep(1)` had worked 0 and waited 1.00.

  MySQL answers all connections from one process, so it is asked this way when it is installed on a Mac too. It keeps these numbers only once they are switched on, in `setup_consumers` and `setup_instruments`. `sharp test`, `sharp run` and `sharp task` switch them on in the server the program uses. A program started without `sharp`, as in production, changes nothing there. Where they are off, the line says `by the clock` and names the statements that switch them on. The login needs `SELECT` and `UPDATE` on `performance_schema`, which `root` of the official image has.

What neither names is time in line. Where a right is missing, the clock counts. The line says `by the clock`, and names the `GRANT` that ends it.

## The rest

- **A started program:** the system's count for it and all it started. A PHP# program hands its own steps back. For another one, `sharp` looks 40 times a second at how many of its threads can run, at most the step's cores. The work since the last look, divided by that number, is the slowest core's. When none can run, it is a wait. Four threads of 2 seconds side by side and 1 second alone counted 3.10 beside 80 busy programs, where 20.12 passed on the clock and 3.0 is right. [looks.md](looks.md) has the trials.
- **A build:** each file is measured alone, and dealt over the 8 cores as tests are. What only one thread can do adds to the slowest core whole.
- **Steps side by side on one thread:** each wait is shared evenly by the steps that wait then. Three steps with 0.5 seconds of work each added up to 1.50 of work and 0.27 of waits, where the thread had worked 1.50.
- **Work in another service, such as Docker's image build:** the step reads that service's own count, and gives it to `addWork`.

## Not tried yet

- PostgreSQL and MySQL in a container on a Mac. Their numbers come from the server itself, so the build tries that first.
- Reading a query that still runs from a second connection, before a test is ended at its limit.

## The checks

Each beside four busy programs on every core, and alone:

- A started program with 4 threads of 2 seconds side by side, and 1 second alone after them, prints 9 of work and 3 for its slowest core, within 10%.
- A test whose query works 1 second prints that second as work, and passes a limit of 2. This holds on a Mac for PostgreSQL and MySQL, installed and in a container.
- A single wait of 3 ms in a run of 8 threads is right within 0.5 ms.
- One run of the same tests names the same `slowest core` within 10% on a computer with 12 cores and one with 32.
- 216 tests that wait 0.08 seconds each on PostgreSQL's `pg_sleep` print 2.2 seconds of waits, within 10%, because 27 of them fall to each core. The same on MySQL.
