# What a live list costs, measured

A Rust program read PostgreSQL 18's stream on one thread and compared each changed row with 10,000 to 100,000 different open lists. The machine has 32 threads, and other work shared it.

```text title="One changed row, a million orders"
finding its lists   by company or by prefix        1 to 2 µs, with 10,000 or 100,000 lists
                    by a text anywhere, 10,000     62 µs
                    the most that was read         60,000 to 73,000 changes a second
the whole step      at 4,500 changes a second      24% of one processor, with 4,400 queries a second
from the commit     to the server                  6 to 10 ms at the median, 61 to 67 ms for 99 of 100, and 549 ms
                                                   in the run whose queries used the same disk
                    to the new list                0.5 to 2 ms more
PostgreSQL          for each update                138 to 256 µs of processor time, the same with old rows
                                                   and a reader as without
```

```text title="SQLite"
an update           6 to 7 µs of processor time, 14 to 15 µs with the trigger
another program     its commit is heard after 1.4 ms on a Mac and 3.2 ms on Linux, 200 of 200
```

```text title="10,000 open lists, a Rust server on tokio"
one change reaches all of them   9 to 12 ms
memory of the server             1.1 KB each
```

**The limit:** every server process reads every change of those tables, so a second server adds room for open lists and none for changes. The database is slower than one reader: with each commit on disk, PostgreSQL wrote 1,000 to 4,300 updates a second here, as the machine's other work allowed.

**A trigger with `NOTIFY` is refused,** because PostgreSQL commits such transactions one at a time. It took 4,139 to 4,787 updates a second down to 283.
