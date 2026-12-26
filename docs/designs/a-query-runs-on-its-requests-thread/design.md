# A page that reads the database costs what it costs in Rust

## Request

The language owner, 12-26:

> and how do we make sure our web server is ABSURDLY fast & can take millions of request per second?

One processor gives a second of work each second. A million requests a second on 16 processors leave 16 µs for each. So this design holds the processor time of a page that reads a row, beside the same page in Rust.

> would this or ANY of hte existing ORM shit bottleneck that?

Yes, in two places. `an-apps-rows-leave-eloquent/design.md` ends the first, the mapping worked out while the app runs. This design ends the second, the driver beneath it.

> if so, propose a clean way for shit.

A query runs on the thread of its request, and an object is made from the bytes the database sent.

## Related requests

- **12-23:** "as fast as native rust or within 20% of native rust". That is the limit in `Done when`.
- **12-26:** "I WANT RAW SPEED".
- **12-18:** "I don't want php to be part of our stack". The native build has no database driver yet, so this one is written for it alone.

## Problem

A web app answers from its database. A page that reads one row through `DbContext` takes 109 µs of processor time in the web app, and one that reads 100 takes 1,370. The same pages in Rust, with axum and tokio-postgres, take 14 and 52. With the mapping written by the build they take 64 and 417, so most of the distance stays.

### Cause

Processor time of a `Database.query` page, in µs:

```text
                                     PHP#, 1 / 100 rows    Rust, 1 / 100 rows
the request itself                       9.5 /   9.5            6.6 /  6.6
preparing and sending the query          11  /  17              3.5 /  5.1
waiting and waking                       15  /  34              0.4 /  1.1
reading the answer                        4  /  18              3.3 / 39, with all below
text of the rows, written and read        1  /  43
code of the query and the page           14  / 126
writing the response                      4  /  12
```

1. A query leaves the request's thread. The driver runs on one I/O thread for the whole process, and a pipe wakes the request again.
2. The answer crosses between the two as text, in PHP's `serialize` format, and becomes a map for each row before it becomes an object.
3. Each query is prepared again, though its connection stays open. That costs PostgreSQL 57 µs in place of 21.

**Root cause:** the driver stands outside the program. PHP's engine can't wait for a socket without blocking its thread, so the driver got a thread and a text format of its own.
**Also causes:** each other `async` call of the engine's build waits through the same pipe. The native build has none of it.
**Proof:** the table, from `perf` stacks of each page. The pages by hand under `Architecture` show what is left without the three.
**Decided by:** the PHP# orchestrator.

## Why

The web app of the one-row page needs at most 17 µs of processor time where it needs 109, and PostgreSQL about 21 where it needs 57.

## Goal

"I WANT RAW SPEED"

## Current state

A developer writes `await data.orders.filter(o => o.paid).toList()`, and their server answers a one-row page in 109 µs of its processors' time.

## Solution

The native runtime gets the drivers for PostgreSQL, MySQL and SQLite. A worker waits for its own queries, keeps each statement prepared, and hands the columns to the class's row function as they came.

## Ways

| | Faster driver, still on its own thread | The driver on the request's thread |
| --- | --- | --- |
| "within 20% of native rust": one row | no | yes |
| "within 20% of native rust": 100 rows | no | yes |
| "I don't want php to be part of our stack" | no | yes |
| every call of `Database` and `DbContext` stays | yes | yes |
| a slow query holds up no other request | yes | yes |

The first way was built. With the statement kept and values in place of text, the `Database.query` page took 44 and 192 µs.

## User's perspective

- **They can** serve the same visitors with fewer processors.
- **Stays:** each call, each setting, and each error with its text.
- **They give up** nothing.

## UX

A developer opens a page of 100 orders under load. They write nothing new. UX.md: none.

## Architecture

```diff
  a worker thread
    the request's code
      DbContext, Database
-       a call as text ─▶ pipe ─▶ the I/O thread ─▶ tokio-postgres ─▶ PostgreSQL
-       a map for each row ◀─ PHP's serialize text ◀─ pipe
+       sharp/runtime's driver, on this thread's event loop ─▶ PostgreSQL
+       the row function ◀─ the columns, as the bytes that came
```

- **The query is one more thing the worker's loop waits for,** as the visitor's socket is. An `async` method is a coroutine there already, so the worker goes on with another request meanwhile.
- **A connection belongs to one worker,** because its socket is on that worker's loop. The process still holds at most 100 for one address and user. At the limit, a worker that needs one has another worker close its longest idle one, then opens its own. If none is idle, it waits as today.
- **A statement stays prepared on its connection.** Each keeps the 100 used last.
- **A migration may change a table while the app runs.** PostgreSQL then refuses a kept statement with "cached plan must not change result type". The driver prepares it again and runs it once more. Inside a transaction, the transaction runs again, as after a conflict.
- **The row function reads each column by its place,** from the answer's bytes. `DbContext` keeps those bytes as the copy a save compares, and finds an object by its class and its key. `Database.query` still gives maps, made straight from the columns.
- **SQLite** has no socket to wait for. Each of its connections has a thread, as in sqlx, and hands over values in place of text.

### What it gives

The page as the compiler will write it was written by hand in Rust: one event loop for each worker, the kept statement, the row function, the objects by their key, and each row kept. Processor time of the web app, medians of 8 rounds on 8 processors, with other work on the machine:

```text
                                  1 row     100 rows
today                             109 µs    1,370 µs
the mapping written by the build   64 µs      417 µs
by hand, with this driver          13 µs       63 µs
Rust, axum and tokio-postgres      14 µs       53 µs
the limit, 1.2 times Rust          17 µs       64 µs
```

Those 8 processors answered 190,000 one-row pages a second, and 370,000 with no query. PostgreSQL works another 13 µs for each row's page. Code that the compiler writes may take longer than code by hand, so `Done when` measures the real one.

### The five questions

1. **One Precedent?** sqlx, for all three databases: the query runs in the task that asks, a connection keeps its last 100 statements, and a row gives typed columns. The pool keeps Npgsql's limits, which the library has today.
2. **Does each Module's Precedent still hold?** Yes. `Sharp.Data` stays Entity Framework Core's.
3. **From first principles:** the answer is stored once, in the bytes that came. The object is made from them.
4. **Does today's Architecture support it?** The native build's does: its tasks and its server share one loop for each worker.
5. **One call for each action?** Yes, and none is added.

No Decision is added.

## sharp-runtime, `sharp/runtime`

### Capabilities

```diff
- - None yet. A PHP# developer reaches the library through a native build, which no released sharp makes yet.
+ - A PHP# developer can read and write PostgreSQL, MySQL and SQLite from a native program. (not built)
```

### Precedent

```diff
+ - The database drivers: sqlx. Its pool is one for the process, and here each worker owns its connections, because a worker's objects never cross to another thread.
```

### API

```diff
  - PHP's functions, each answering as it does on PHP's engine: `string`, `number`, `math`, `bcmath`, `pcre`, `filter`, `format`, `pack`, `base64`, `child`, `stream`, `csv`, `date`, `process`, `hash`, `html`, `json`, `url`, `clock`, `file`, `network`, `random`, `resource`, `sort`, `ctype`, `mbstring`, `mt`, `normalizer`, `var`, `ini`, `memory`, `version` and `array`.
  - PHP's `mixed` and `array`: `mixed` holds a value of any type, and an ordered array of them.
  - The values compiled code and these functions pass each other: `value` holds a `string`, a `List`, a `Map`, a `Set` and a closure, each one pointer to a counted object.
  - The functions compiled code calls: `value` joins and compares `string`s and builds and grows a `List`, a `Map` and a `Set`, `console` writes a line to standard output, or to PHP's output buffer when one is open, `record` writes the values a checked spec example claims, and `throw` names an exception's class, and ends the program on an exception no code catches, or when it has no memory left. `cycles` frees objects that only hold each other, and answers PHP's `gc_` functions. `builtin` holds PHP's functions as compiled code calls them.
  - The HTTP server, in `server`: `run` serves an `App`, such as a Rust function of a `Request` that returns a `Response`, over HTTP/1.1, and HTTP/2 on TLS. An app calls `flush`, `finish` and the rate limits while a request runs. php-http serves PHP's engine with it. `run_replaceable` serves it from a worker process, so the app's file can be replaced while it serves.
  - A native web program links `web`, which holds the library and the server, and calls `sharp_serve` with the function that answers a request. In such a program each function and each turn of a loop reads `sharp_ending`, and asks `sharp_request_ended` once it isn't 0, which ends a request past `request-timeout`, or one that allocates past `heap-hard-limit`.
+ - The database drivers, in `database`: `open`, `query`, `execute`, `batch`, `listen` and `close` for each kind of database. `query` gives rows whose columns are read by their place.
```

### Depends on

tokio, and PostgreSQL's and MySQL's protocols through tokio-postgres and mysql_async, as `ext/sharp` today. SQLite through rusqlite.

## Sharp.Data, `sharp/composer/library/Sharp/Data`

### Capabilities

No line changes.

```diff
  # Sharp.Data

  - A PHP# developer can store an app's objects in a database.
  - A PHP# developer can find stored objects by a condition the build checks.
  - A PHP# developer can load an object's related objects with it.
  - A PHP# developer can read a list one page at a time.
  - A PHP# developer can change several things together or not at all.
  - A PHP# developer can run SQL of their own.
  - A PHP# developer can change a database's tables with migrations.
  - A PHP# developer can keep a value in a cache that several servers share.
  - A PHP# developer can let one process at a time do a job.
  - A PHP# developer can wait for a notification from PostgreSQL.
  - A PHP# developer can let an app's user pick the columns a list searches and sorts by.
  - A PHP# developer can find objects by their related objects.
  - A PHP# developer can change or delete every row that meets a condition.
  - A PHP# developer can add rows, and change the ones that are there, in one statement.
  - A PHP# developer can put a condition on every read of a class.
  - A PHP# developer can store a list or an object inside a row.
  - A PHP# developer can store which case an object is in, with that case's own values.
  - A PHP# developer can run a rule on every save, and refuse the save.
  - A PHP# developer can check the final state of a transaction, and refuse the commit.
  - A PHP# developer can start a checked query from SQL of their own.
  - A PHP# developer can see what a save changes.
```

### Precedent

`Precedent.md` stays.

### API

No call changes. `DriverConnection`, which is internal, calls the runtime in place of the text it writes and reads.

### Depends on

sharp/runtime.

## Related work

Decisions: "A connection belongs to the process", which comes with the pool that is being landed. The limit and the reset stay the process's, and a worker is where a connection stands.

Designs: `an-apps-rows-leave-eloquent/design.md` writes the row function this driver calls. `php-leaves-the-compiler/design.md` brings the native server and deletes `ext/sharp`, with the driver of today.

Other projects: none.

## Overlaps

None.

## Verification

- The tests of `Sharp.Data` pass on the native build with PostgreSQL, MySQL and SQLite.
- 300 requests that each run a query of one second, on 8 workers, all answer, and a page with no query answers meanwhile.
- `pg_stat_activity` never holds more than 100 connections of the app, also when one worker needs one and the others hold them idle.
- An app reads a table each 10 ms while a migration changes a column's type. Every request answers 200.

## Done when

- A page that reads one row through `DbContext`, and one that reads 100, each take at most 1.2 times the processor time of the same page in Rust, on the same machine in the same rounds.
- The four checks above pass.
- `DriverConnection` neither writes nor reads text of its own format: `git grep unserialize` finds nothing in it.

## Revisions

1. The first.
