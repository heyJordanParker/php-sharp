# Verified TLS and safe timeouts by default in Postgres and MySQL drivers

## Request
> 2027-01-01: "I want to make a high % of those mistakes impossible in php#. We want agents to have one way to write code – the correct way."
> 2027-01-01: "Separately we need postgres support and mysql support for sure."
- Verified TLS & safe timeouts: eliminates `dbdeslop.com` Rule 28 by enabling `tokio-rustls` certificate verification by default for non-localhost Postgres and MySQL connections, setting default `connect_timeout`, `statement_timeout` / `max_execution_time`, and `idle_in_transaction_session_timeout`, and surfacing background connection-driver errors.

## Related requests
> 2027-01-01: Portable `Sharp.Data` abstraction across Postgres, MySQL, and SQLite.

## Problem
`ext/sharp/src/postgres.rs` hardcodes `tokio_postgres::connect(config.trim(), NoTls)` and `ext/sharp/src/mysql.rs` sets no TLS options. Neither driver sets default `connect_timeout`, `statement_timeout` / `max_execution_time`, or `idle_in_transaction_session_timeout`, and `postgres.rs` silently drops background connection errors. Any production PHP# app connecting to managed Postgres or MySQL risks plaintext credentials, hung sockets, and stuck locks.

## Why
Every PHP# Postgres and MySQL connection is encrypted, certificate-verified, and timeout-bounded out of the box with zero per-app boilerplate.

## Goal
One safe default database connection configuration across both the engine (`ext/sharp`) and native runtime (`sharp/runtime`).

## Current state
- `ext/sharp/src/postgres.rs:144,334,377` hardcodes `NoTls` and drops background connection `Err(_)` silently.
- `ext/sharp/src/mysql.rs:230-250` does not enable TLS verification.
- Neither driver sets default `connect_timeout`, `statement_timeout` / `max_execution_time`, or `idle_in_transaction_session_timeout`.

## Root cause
Both database drivers were wired up for local Docker test databases without TLS or timeout defaults.

## Solution
Update the Postgres and MySQL drivers in `ext/sharp` and `sharp/runtime` (copying Rust `sqlx` / `tokio-postgres-rustls` safe defaults):
- **Verified TLS by default:** Wire `tokio-rustls` with system/webpki root certificates into both Postgres and MySQL drivers. Enable verified TLS automatically for all non-localhost hosts (`localhost`, `127.0.0.1`, `::1`, and Unix sockets allow plaintext by default). Disabling TLS or skipping certificate verification requires explicit `sslmode=disable` / opt-in on the connection options.
- **Safe default timeouts:** Set `connect_timeout = 5s`, `statement_timeout = 30s` (Postgres) / `max_execution_time = 30000` ms (MySQL), and `idle_in_transaction_session_timeout = 60s` (Postgres) on every new connection unless overridden in connection options.
- **Surface connection errors:** Log and propagate background connection-driver errors on the pool/connection instead of swallowing `Err(_)`.

## Ways
| Requirement / Capability | CURRENT | Verified TLS + timeouts by default (picked) | Opt-in TLS/timeouts |
| --- | --- | --- | --- |
| Non-localhost Postgres/MySQL encrypted & verified by default | no | yes | no |
| Bounded connect, statement, and idle-in-tx timeouts | no | yes | no |
| Local dev (`localhost`/`127.0.0.1`/socket) works without cert setup | yes | yes | yes |

- `CURRENT` fails: `NoTls` hardcoded, no timeouts, silent background error drops.
- Opt-in fails: agents forget TLS/timeout flags on new apps.

## User's perspective
Developers pass a normal Postgres or MySQL URL and get verified TLS on remote hosts plus bounded connect, statement, and idle-in-transaction timeouts automatically. Localhost/socket dev databases continue working with zero setup.

## UX
```sharp
// Production remote DB: verified TLS + 5s connect + 30s statement + 60s idle-in-tx timeouts automatically
scoped Database = new SystemPostgresDatabase(env.require("DATABASE_URL"));
```
UX.md diff: none.

## Architecture
Before:
```
SystemPostgresDatabase / SystemMySqlDatabase -> ext/sharp & sharp/runtime (NoTls, no timeouts, silent Err drop)
```
After:
```
SystemPostgresDatabase / SystemMySqlDatabase
  -> ext/sharp & sharp/runtime (tokio-rustls verified TLS for non-localhost, 5s/30s/60s timeouts, surfaced errors)
```

Boundary rule: the database driver layer owns TLS negotiation, default timeouts, and connection-task error reporting so every `Database` caller inherits safe defaults.

Refusal checks: none.

Five Architect questions:
1. Precedent: Rust `sqlx` + `tokio-postgres-rustls` (TLS verification by default, explicit opt-out, session timeouts on connect).
2. Whole-system precedent: holds across `ext/sharp` and `sharp/runtime`.
3. First principles: remote DB connections cross untrusted networks and hold server locks; encryption and timeouts are connection invariants, not per-query options.
4. Today's architecture: `rustls` is already linked in `sharp/runtime` and `ext/sharp`; wiring `tokio-rustls` adds zero C OpenSSL dependency.
5. One simple call: existing `SystemPostgresDatabase` and `SystemMySqlDatabase` constructors gain safe defaults with optional `connectTimeout`, `statementTimeout`, and `idleInTransactionTimeout` overrides.

Files changed: `ext/sharp/src/postgres.rs`, `ext/sharp/src/mysql.rs`, `ext/sharp/Cargo.toml`, `sharp/runtime/src/database.rs`, `sharp/runtime/Cargo.toml`, `sharp/composer/library/Sharp/Data/SystemPostgresDatabase.sharp`, `sharp/composer/library/Sharp/Data/SystemMySqlDatabase.sharp`.
Decisions added/replaced: none.

### Breadboard
| Place | Affordance | Wired to |
| --- | --- | --- |
| `ext/sharp/src/postgres.rs` | `connect()` | `tokio-rustls` verified TLS (non-localhost) + `connect_timeout` + `SET statement_timeout` + `SET idle_in_transaction_session_timeout` |
| `ext/sharp/src/mysql.rs` | `connect()` | `rustls` verified TLS (non-localhost) + `connect_timeout` + `SET SESSION max_execution_time` |

## sharp-runtime, `sharp/runtime`
### Capabilities
```diff
- - None yet. A PHP# developer reaches the library through a native build, which no released sharp makes yet.
+ - Postgres and MySQL connections negotiate verified TLS by default on non-localhost hosts and enforce default connect, statement, and idle-in-transaction timeouts.
```
### Precedent
Rust `sqlx` + `tokio-postgres-rustls`. Deviations: none.
### API
```diff
  - PHP's functions, each answering as it does on PHP's engine: `string`, `number`, `math`, `bcmath`, `pcre`, `filter`, `format`, `pack`, `password`, `base64`, `child`, `stream`, `csv`, `date`, `process`, `hash`, `html`, `json`, `url`, `clock`, `file`, `network`, `random`, `resource`, `sort`, `ctype`, `mbstring`, `mt`, `normalizer`, `var`, `ini`, `ini_file`, `memory`, `version`, `scan`, `signal`, `socket`, `syslog`, `iconv`, `idn`, `grapheme` and `array`.
  - PHP's `mixed` and `array`: `mixed` holds a value of any type, and an ordered array of them.
  - The values compiled code and these functions pass each other: `value` holds a `string`, a `List`, a `Map`, a `Set` and a closure, each one pointer to a counted object, and `shared` the value that variables hold together, as PHP's reference.
  - What compiled code and interpreted code find each other by: `names` declares a function, a class and its methods, and calls one by its name.
  - The functions compiled code calls: `value` joins and compares `string`s and builds and grows a `List`, a `Map` and a `Set`, `console` writes a line to standard output, or to PHP's output buffer when one is open, `record` writes the values a checked spec example claims, and `throw` names an exception's class, and ends the program on an exception no code catches, or when it has no memory left. `cycles` frees objects that only hold each other, and answers PHP's `gc_` functions. `any` makes a collection that goes into a `mixed` the array PHP reads it as. `any` puts a collection into a `mixed`: a `List` as the array PHP reads it as, a `Map` and a `Set` as themselves. `builtin` holds PHP's functions as compiled code calls them.
  - What a native test program says to `sharp test`, in `tests`: the tests of its share, then what each one threw.
  - The HTTP server, in `server`: `run` serves an `App`, such as a Rust function of a `Request` that returns a `Response`, over HTTP/1.1, and HTTP/2 on TLS. An app calls `flush`, `finish` and the rate limits while a request runs. php-http serves PHP's engine with it. `first_process` runs every server's first process, which starts each worker and serves nothing, and `run_replaceable` serves an app from such a worker, so the app's file can be replaced, and a full cache moves the app to a new worker, while it serves.
  - A native web program links `web`, which holds the library, the server and the interpreter, and calls `sharp_serve` with the function that answers a request. What PHP writes while a request is answered is in its response, and a `Console` line or a warning goes to standard output. In such a program each function and each turn of a loop reads `sharp_ending`, and asks `sharp_request_ended` once it isn't 0, which ends a request past `request-timeout`, or one that allocates past `heap-hard-limit`.
+ - Database drivers (`database`): Postgres and MySQL connections default to verified TLS (non-localhost), 5s connect timeout, 30s statement timeout, and 60s idle-in-transaction timeout, surfacing driver errors.
```
### Depends on
`tokio`, `rustls`, `tokio-postgres`, `mysql_async`.

## Related work
Decisions: none.
Designs: complements `docs/designs/sharp-net-http/design.md`.
Other projects: none.

## Overlaps
none.

## Verification
- Postgres TLS integration test: non-localhost host connects over verified TLS, rejects self-signed cert unless custom root is supplied, and `SHOW statement_timeout` / `SHOW idle_in_transaction_session_timeout` return `30s` / `60s`.
- MySQL TLS integration test: verifies TLS handshake on non-localhost and `SELECT @@max_execution_time` returns `30000`.
- Timeout test: `SELECT pg_sleep(5)` with `statementTimeout: Duration.ofMillis(200)` aborts with timeout error and returns a clean connection to the pool.

## Done when
- `rg "NoTls" ext/sharp/ sharp/runtime/` returns only the explicit localhost/opt-out branch.
- Postgres and MySQL TLS, timeout, and error-surfacing integration tests pass on both macOS and Linux.

## Revisions
- rev 1: Initial design following approved proposal for verified TLS and safe timeout defaults.
