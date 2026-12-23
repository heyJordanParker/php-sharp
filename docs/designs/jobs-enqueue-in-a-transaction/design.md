# A transaction's body can enqueue a job

The thread is #th_hq6icfzlhh2l.

## Problem

An app that saves a row and enqueues its job in one transaction doesn't build. constructor hit it, and writes `BEGIN IMMEDIATE` and `COMMIT` by hand meanwhile. Every app on `Sharp.Jobs` that saves a row with its job meets it. `docs/spec.md` promises it, in the section on events: "Inside a `Database.transaction` the row commits or rolls back with the caller's work."

### Cause

`Database.transaction` takes a `Function<Async<T>() uses Database, Events>`. `Jobs.enqueue` reads `Clock.now` for the row's times, so its call has the effect `Clock`, and the body may not hold it.

With it back, on 0.24.148: a `transaction` whose body calls `jobs.enqueue` stops with `invalid-argument`: "This lambda reaches `Jobs.enqueue`, which calls `Clock.now` with the effect `Clock`, so a `Function<Async<int>() uses Database, Events>` cannot hold it."
With it taken away: the builder runs the same program with `Clock` in the list, before anything else. If another effect is then named, it posts that and waits.

## Sharp.Data

### Capabilities
none changes. The spec's line becomes true.

### Precedent
.NET's `TransactionScope` with Hangfire's SQL storage: `BackgroundJob.Enqueue` inside the scope commits or rolls back with the caller's rows. No deviation.

### API changes
```diff
- public async T transaction<T>(Function<Async<T>() uses Database, Events> body)
+ public async T transaction<T>(Function<Async<T>() uses Database, Events, Clock> body)
```
Every body that builds today still builds.

### Depends on
unchanged.

## Overlaps

none.

## UX changes

none.

## Architecture

The list protects one thing: the database can refuse a transaction, and then the whole body runs again. So a body holds no effect that must not happen twice, such as an email or a request. Reading the time twice is harmless, and the second run must read the new time. `Http`, `Mail`, `Files` and `Process` stay refused.

## Verification

1. A body that enqueues a job builds, on SQLite, PostgreSQL and MySQL. After it returns, the row and the job are there.
2. A body that throws after `enqueue` leaves neither.
3. A body that conflicts once and runs again leaves one row and one job.
4. A body that sends a request with `Http` is still refused.

## Done when

The four checks hold on the `sharp` the land run built, and the changelog names the fix.

## Revisions

1. First version.
