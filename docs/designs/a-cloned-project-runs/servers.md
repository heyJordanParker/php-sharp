# What a project's servers cost, and what happens when one fails

The programs come from conda-forge, which builds PostgreSQL, MySQL, Redis, MinIO and Garage for the Mac and both Linux processors, and ships their security fixes. PHP# builds none. A server it doesn't have, such as Mercure, comes from its maker's own archive for each platform, by its `url`. `sharp.lock` pins its SHA-256, as it does for every other.

## In order, before the program starts

1. The session starts, or is there already.
2. A new data folder is a copy of an empty one, made once on each computer. On APFS and Btrfs the copy shares its blocks.
3. The session listens on 127.0.0.1, at a free port for each server, with a password made for this folder. It starts the server at the first connection, and passes the bytes on.
4. `sharp` sets the variables, applies the migrations that are missing, and runs the app's `Seeding`.

`sharp` does this while it checks the code, because the last build already knows which servers are needed.

`sharp test` keeps one migrated and filled database, and gives each run a copy of it. The copy is made while the code is checked, and deleted after the run. A changed migration or `Seeding` makes it anew.

Each PostgreSQL that `sharp` starts takes 200 connections and 64 locks for each transaction. All connections share one lock table of the two multiplied, 12,800 locks, so one transaction takes more than 64 while locks are free, and the 650 tables the larger of our web apps locks at once in its tests fit. With 256, ten worktrees on a Mac held 421 MB.

It also takes `shared_buffers=16MB`, `max_wal_senders=0`, `wal_level=minimal` and `max_logical_replication_workers=0`, and from version 18 `io_method=sync`, so that ten worktrees fit in 400 MB. So it feeds no replica and no logical replication.

## The rules

- **Which servers:** the compiler sees which variable reaches the address of a `SystemPostgresDatabase`, a `SystemMySqlDatabase`, a `SystemSqliteDatabase` or a `RedisConnection`. When it has no value, `sharp` starts that server, or names a file in `.data/` for SQLite, and sets it. A PostgreSQL has two kinds of user:
  - The name is the `user` that the code passes to `new SystemPostgresDatabase(address, user, password)`, when it is a text.
  - `sharp` runs the migrations as `sharp`, because they create the roles and the extensions.
  - The app's address names `sharp_app`, which is no superuser, owns the database and may create tables, so no code connects as a superuser.
  - After them, it gives each named user a login with this folder's password, and creates the user when no migration did. It is never a superuser.
  - A variable that reaches `password` gets that same password. One that reaches `user` is named as missing, because only the developer knows it.

  Under `SHARP_ENV=Production`, and in a published image, it supplies nothing.
- **How long:** a server stops 15 minutes after its last use, and the session ends 30 minutes after that, or when its folder is gone. Both numbers are Encore's.
- **Tests** connect to a server itself and not through the session, because `sharp test` knows which ones its tests reach.
- **Whose rows:** each folder has its own. Tests have a second copy of each server under `.data/test/`, PostgreSQL and MySQL too: a role and a MySQL user belong to the whole server, so a second database on the app's server can never take a migration that creates one. A server of the tests' own runs each migration on an empty server, as CI does. They take no server's address from `.env`, so no test meets a developer's rows. An address in the shell is used by tests as today, for CI.
- **`sharp build`** installs only the pinned `sharp` and the packages.
- **A host name:** an app that finds its customer by it is opened at `http://testing.localhost:3000`, which each browser sends to this computer.
- `sharp update` moves a server to a newer minor version. A new major one is refused with "Run `sharp database upgrade`.", which keeps the rows.
- **The port:** `sharp run` and `sharp watch` take 3000, or the next free one when nobody chose one. A published container image keeps 8080, so no deployed app moves.
- `sharp new` writes `requires-sharp`, and no `.env.example`.
- The spec says that stopping `sharp` stops what it started. It stays true for the app, and the session's servers are named there.
- **Extensions:** when a migration says `CREATE EXTENSION`, `sharp` installs that extension's program from conda-forge first, and `sharp.lock` pins it. One it doesn't have fails with its name.
- **Tables:** `sharp` migrates a database it supplied. For any other, `sharp database update` stays the developer's call.

## A setting

- The last build knows each name that `require` or `variable` is given as a text, with its type and its line. Before the app starts, `sharp run` reads each value into its type, with or without `--no-build`.
- **A missing one,** on a developer's computer, is named and the app starts, because only a person can get a key. Under `SHARP_ENV=Production` the app ends with exit 1, so the platform keeps the version before it running.
- **A wrong one** ends it with exit 1 in both places, before the first request.
- `T` is any type that a form's field or a command's option can have, read in the same way: a number, a `bool`, a `Url`, an enum, or a type of the app with its own rule.
- The type comes from where the value goes, so `environment.variable("REGION") ?? "eu"` stays as it is.
- A value that doesn't fit throws an `ArgumentException` that names the variable and the type. `FakeEnvironment` does the same.

## A service

- It takes a task's keys. As a task's, its `env` is for its own command alone.
- `provides` holds the variables it gives to the app, its workers, each task and each other service. Two services that provide one variable are a compile error that names both.
- Under `[feature.test.services]` it is there for `sharp test` alone, and so is what it provides.
- Its program comes from `[conda-dependencies]`, which every task and service finds first on its `PATH`.
- `{{ port }}` is the one that starts it. A server with more of them names each, as `{{ port.admin }}`, and all are free ones.
- It is ready when its port answers, and isn't started when the developer gave each value it provides.
- `depends-on` runs a task first, such as `bun install`. The app has the same key under `[workspace]`, for `sharp run`, `sharp watch` and `sharp test`.
- **Keys:** `{{ secret }}` is made once and kept in `.data/`, and `SHARP_KEYS` gets one the same way.
- **What stays on disk:** `.data/` goes with its folder. A server's program that no project used for 30 days is deleted, as is a `sharp`.

## Measured

conda-forge's builds, on a Mac at a load of 40 to 80 and in an empty Debian container on Linux at 64:

- **PostgreSQL 18, with `pgvector`:** installed on the Mac in 4.8 seconds, 132 MB with every library it needs. 22 MB of memory while it runs.
- **PostgreSQL 19, Linux, with the settings above and 256 locks:** idle after one query, one server holds 43 MB and ten hold 310 MB, so 31 MB each. It is the proportional set size of its processes, where ten share the program's pages, so ten worktrees have to run it from one folder. With only those 200 connections and 256 locks, one holds 56 MB and ten hold 415 MB.
- **PostgreSQL, Mac:** empty folder once 2.8 seconds, start 0.49, a copy of a database 0.27.
- **PostgreSQL, Linux:** empty folder once 3.1 seconds, start 0.11, a copy of a database 0.08.
- **MySQL 9.7, Linux:** empty folder once 7.7 seconds.
- **MySQL 9.6, its maker's build, Mac:** start 0.5 seconds, 251 MB.
- **Redis 8.12, Mac:** its first start 0.8 seconds, 8 MB.
- **MinIO, Mac:** its first start 2.4 seconds, 253 MB.

## What many worktrees hold

- **One whose page reads PostgreSQL and Redis** holds about 30 MB. Ten hold about 300 MB.
- **One that also stores a file** holds MinIO too, at 253 MB, until 15 minutes after the last file.
- **Garage in its place** is an app's own choice, in one line of `sharp.toml`.

## How long a run waits

- **The first use after a break** waits for the start: 0.1 to 0.5 seconds for PostgreSQL. The migrations use it while the code is checked, so most of that passes beside the check.
- **Every later run** starts nothing and stops nothing. A test run waits for its copy only when the copy takes longer than the check.
- **A run whose tests reach no server** waits for none, so 10,001 tests that take 0.48 seconds today take the same.

## When something goes wrong

- **`sharp` is killed.** The session goes on, and ends as it does after any command.
- **The session is killed.** The next command finds its servers by `.data/`, and takes them over. With no next command, a server ends with the next `sharp` on that computer that finds its session gone.
- **The folder is deleted.** The session sees it within seconds, and ends its servers.
- **`sharp` runs as root, as in a container.** PostgreSQL refuses to, so `sharp` starts it as the user `nobody`. I ran it as that user in the Debian container.
- **`sharp build` and `sharp publish`** leave `.data/` alone, and no image holds it.
- **A new major version of PostgreSQL** can't read the old folder. `sharp database upgrade` keeps the rows, by a dump from the old one into the new, as `encore postgres upgrade` does.
