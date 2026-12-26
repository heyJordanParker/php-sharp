# What the driver gives, measured

The driver was written by hand in Rust, with all of the above but the savepoint, and with the row function, the objects by their key, and each row kept. Processor time for each request, medians of 8 rounds, web app on 8 processors and PostgreSQL on 8:

```text
                                       web app            PostgreSQL
                                    1 row   100 rows    1 row   100 rows
today                               109 µs  1,370 µs    57 µs   128 µs
the mapping written by the build     64 µs    417 µs
by hand, with this driver            11 µs     60 µs    13 µs    58 µs
  after a request that left something 15 µs             28 µs
  in a transaction of its own        19 µs              25 µs
Rust, axum and tokio-postgres        13 µs     52 µs    12 µs    49 µs
the limit, 1.2 times Rust            16 µs     62 µs
```

- **What a server gives:** those pages came at 330,000 a second with one row, 81,000 with 100, and 610,000 with no query.
- **What held it there:** the web app's processors were busy for less than half of the time at one row. PostgreSQL's requests waited for a processor 55% of the time, because other work ran on the same machine. So past this design the database is the limit, and each processor it gets adds 77,000 one-row pages a second.
- **Moving a connection costs little.** With 16 connections for 8 workers, nearly each request took one from another worker, and the page took 15.5 µs.

Code that the compiler writes may take longer than code by hand, and 100 rows have 2 µs to spare. `Done when` measures the real one.

## How it was measured

`oha` with 64 connections, 0.7 s for each page in each round, the pages taking turns. The processor time is what Linux counted for the container of the web app and of PostgreSQL 18.6, divided by the answers. The host has 32 processors, and other work held 50 to 65 of them wanted. The two rows of `today` and of the mapping come from the 0.24.209 image, in earlier rounds on the same host.

A table changed inside a read transaction gave "cached plan must not change result type", and after `ROLLBACK TO` the savepoint the statement ran when it was prepared again.
