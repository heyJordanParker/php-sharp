# What happens to a connection between two requests

- **A connection belongs to the process, as the pool has it,** and a request borrows it. A worker takes an idle one that it used last, else any idle one. That one's socket then leaves the other worker's loop and enters its own, which opens nothing. A new one opens only when none is idle and fewer than 100 are open. At 100 the next request waits, as today.
- **A connection is reset only when something was left on it.** A read that the build wrote leaves nothing. A write, SQL of the app's own, `connectionOpened` and `listen` may. After one of those, the next request's first query brings the reset ahead of it, in the same packet, as Npgsql does.
- **A statement stays prepared on its connection.** Each keeps the 100 used last.
- **A migration may change a table while the app runs.** PostgreSQL then refuses a kept statement with "cached plan must not change result type". No body runs a second time for it:
  - Outside a transaction, the driver prepares the statement again and runs it.
  - The first statement of a transaction travels with its `BEGIN`. The driver rolls back, begins again and runs it. Nothing had happened in it yet.
  - Before a later statement that this transaction has not run yet, the driver sets a savepoint in the same packet. It goes back to that, and runs the statement prepared anew. pgjdbc does this as `autosave=conservative`. One that the transaction ran already needs none, because its lock keeps the migration out.
