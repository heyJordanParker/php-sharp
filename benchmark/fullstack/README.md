# A whole web app beside axum and net/http

Three servers answer the same seven requests from the same database:

- `app`: a PHP# app on `Routes`, `DbContext` and a view, compiled to a native program
- `axum`: axum with SQLx and askama
- `go`: net/http with pgx, or go-sqlite3, and html/template

The requests are modelled on TechEmpower's, and on what an app adds to them:

- `json`: one object as JSON
- `product`: one row by its key
- `queries`: 20 rows by their keys, each its own query
- `updates`: 20 rows read one by one, changed, and saved in one transaction
- `order`: one row with its customer and its lines
- `buy`: a posted order, checked, and written with its lines in one transaction
- `catalog`: a page of 50 rows as HTML, with every text escaped

## Run it

`run.py` compares the answers of the three before it loads any, so none is fast because it does less. They take turns in
each round, and it prints the medians. It needs `wrk`, and starts PostgreSQL in a container where none listens on port
55432.

```bash
benchmark=benchmark/fullstack; out=sharp/build/fullstack; mkdir -p $out
# The library and the system's own are the ones sharp/bin/native-release makes, as sharp/bin/native-program names them.
(cd $benchmark/app && sharp debug native ../../../$out/sharp --runtime "$SHARP_WEB_ARCHIVE" --system "$SHARP_SYSTEM_LIBRARIES")
(cd $benchmark/axum && cargo build --release --target-dir ../../../$out/axum-build)
ln -s axum-build/release/fullstack-axum $out/axum
(cd $benchmark/go && go build -o ../../../$out/go .)
WRK=$(command -v wrk) python3 $benchmark/run.py --tests json,product,queries
```

`--database sqlite` loads the same app over SQLite. The PHP# program for it is `sharp-sqlite`, compiled from a copy of
`app` whose `app/Module.sharp` is the one in `sqlite`, beside that folder's `WriteAheadLog.sharp`.

`--pause 3` has each connection wait 3 ms on average before each request. All three then answer the same rate, so their
latencies compare: without it, the server that answers more requests is also the busiest.

## Results

Measured on 2027-01-02 on a Ryzen AI MAX+ 395, each server on 8 of its 32 threads, as medians of 5 to 9 rounds of 2
seconds. Other builds loaded the machine 3 to 8 times over, so single rounds differ by 10 times, and a difference below a
quarter says nothing. PostgreSQL 18 ran with `fsync=off`. No request failed in any round, though one of Go's `updates`
answered none at all. Memory is the resident memory of every process of a server, the pages of its program's file
included.

PostgreSQL, 64 connections:

| test | req/s sharp | axum | go | p99 ms sharp | axum | go | MB sharp | axum | go |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| json | 244,847 | 139,371 | 135,123 | 5.3 | 5.3 | 11.3 | 17 | 11 | 28 |
| product | 173,296 | 69,981 | 82,336 | 6.6 | 5.1 | 11.3 | 21 | 17 | 32 |
| queries | 13,778 | 7,819 | 5,772 | 14.0 | 20.7 | 50.0 | 21 | 23 | 31 |
| updates | 6,151 | 6,261 | 6,275 | 36.8 | 24.0 | 24.8 | 24 | 23 | 29 |
| order | 48,543 | 45,812 | 44,424 | 9.7 | 5.8 | 10.8 | 14 | 20 | 34 |
| buy | 7,714 | 4,201 | 3,443 | 33.3 | 56.5 | 62.4 | 20 | 15 | 28 |
| catalog | 49,232 | 33,920 | 8,533 | 21.6 | 7.2 | 37.6 | 25 | 18 | 43 |

SQLite, 64 connections:

| test | req/s sharp | axum | go | p99 ms sharp | axum | go | MB sharp | axum | go |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| json | 274,232 | 165,504 | 231,213 | 6.5 | 2.9 | 4.9 | 17 | 26 | 23 |
| product | 149,346 | 137,449 | 68,978 | 8.8 | 4.8 | 19.9 | 22 | 40 | 28 |
| queries | 55,729 | 31,562 | 16,284 | 6.3 | 7.1 | 13.8 | 22 | 46 | 31 |
| updates | 14,519 | 3,614 | 2,614 | 8.5 | 482.8 | 588.2 | 25 | 55 | 31 |
| order | 100,449 | 17,419 | 53,232 | 4.8 | 17.9 | 27.4 | 35 | 86 | 74 |
| buy | 9,977 | 8,495 | 5,735 | 30.2 | 878.1 | 824.3 | 26 | 57 | 36 |
| catalog | 100,278 | 8,803 | 9,830 | 3.7 | 14.4 | 49.8 | 24 | 62 | 39 |

PostgreSQL, 512 connections:

| test | req/s sharp | axum | go | p99 ms sharp | axum | go | MB sharp | axum | go |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| json | 264,344 | 243,883 | 106,795 | 15.5 | 12.0 | 56.9 | 24 | 30 | 43 |
| product | 149,093 | 47,814 | 64,863 | 27.1 | 19.5 | 32.5 | 43 | 41 | 51 |
| queries | 15,735 | 5,896 | 7,801 | 100.4 | 116.1 | 132.9 | 36 | 31 | 52 |
| updates | 3,680 | 3,649 | 5,044 | 394.5 | 222.2 | 178.6 | 48 | 33 | 54 |
| order | 53,616 | 31,424 | 38,641 | 34.9 | 31.3 | 47.5 | 50 | 39 | 52 |
| buy | 10,595 | 4,833 | 4,868 | 130.5 | 192.6 | 218.6 | 34 | 37 | 49 |
| catalog | 85,561 | 19,293 | 3,293 | 42.8 | 43.5 | 380.6 | 49 | 48 | 61 |

PostgreSQL, 64 connections, at the same rate (`--pause 3`, and `--pause 30` for `queries`, `updates` and `buy`):

| test | req/s sharp | axum | go | p50 ms sharp | axum | go | p99 ms sharp | axum | go |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| json | 20,292 | 20,059 | 19,351 | 0.03 | 0.04 | 0.04 | 0.2 | 1.4 | 3.2 |
| product | 19,980 | 19,200 | 19,174 | 0.07 | 0.13 | 0.08 | 1.0 | 2.8 | 4.6 |
| queries | 1,871 | 2,040 | 2,042 | 1.24 | 0.98 | 0.56 | 8.6 | 5.9 | 2.7 |
| updates | 1,909 | 1,989 | 1,950 | 1.92 | 0.80 | 0.72 | 13.1 | 4.8 | 5.6 |
| order | 17,703 | 18,575 | 18,076 | 0.45 | 0.16 | 0.16 | 2.6 | 5.5 | 7.1 |
| buy | 1,986 | 2,051 | 1,972 | 0.74 | 1.27 | 0.93 | 7.6 | 6.8 | 10.0 |
| catalog | 18,450 | 17,191 | 13,330 | 0.29 | 0.43 | 1.03 | 2.3 | 4.3 | 31.2 |

What PHP# doesn't win over PostgreSQL:

- `updates` is a tie at 64 connections, and behind Go at 512. A save sends 20 `UPDATE`s in one round trip, where the
  other two send one `UPDATE` written by hand for 20 rows.
  Eight later rounds with 512 connections gave both the same rate, and Go the lower p99 in six.
- The p99 of `product`, `order` and `catalog` is above axum's at full load, and that of `json` too with 512 connections.
  At the same rate all four are below. A request stays on the thread that started it while it waits for the database, so
  it waits too while the system gives that thread's processor to another program. Twice as
  many threads on the same 8 processors, and a shorter scheduler slice for them, lowered no p99 in repeated rounds.
- The p99 of `queries` and `updates` at the same rate is above both, and that of `buy` above axum's.
- axum's resident memory is less on most tests, by 1 to 15 MB. That is the PHP# program's file, whose pages the system
  takes back when it needs them: its own memory, which `run.py` prints as `own MB`, was 2 to 11 MB, where
  axum had 12 to 25 and Go 16 to 35.

Over SQLite, only the p99 of `json` and `product` is above axum's, and that of `json` above Go's.
