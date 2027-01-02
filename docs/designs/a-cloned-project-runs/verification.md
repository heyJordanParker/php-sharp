# The runs that prove a cloned project runs

- The app of the Problem, cloned on a Mac and on Linux with only `sharp` installed: `sharp run` answers 200, and `sharp test` passes. The same with MySQL, SQLite, and a cache in Redis.
- An app shaped as the larger of our two is: two roles, Redis, an S3 store, Mercure, a worker, first rows, and a customer found by the host name. One command shows its page.
- A job's code is changed under `sharp watch`: the next job runs the new code.
- Ten worktrees whose page reads PostgreSQL and Redis alone hold under 400 MB of servers, and none 15 minutes after their runs end.
- Two worktrees run at once, and each counts its own visits.
- `kill -9` on `sharp run`: the rows are there at the next one, and 45 minutes later no process is left.
- A row in the database that `.env` names is still there after `sharp test`, and its tables are unchanged after `sharp run`.
- `DATABASE_URL` in the shell and in `.env`: the shell wins.
- `WORKERS=four`: exit 1 with the error above, and no server started. The same for a `Url`, an enum and a type with a rule. No output holds the value.
- A published image with `WORKERS=four`, and one with no `STRIPE_KEY`: each container ends with exit 1 and answers no request.
- 10,001 tests that reach no database start no server. The second run of one that does takes at most 0.1 seconds longer than on a database that stands.
- A deleted worktree leaves no process, and no file but the shared downloads.
