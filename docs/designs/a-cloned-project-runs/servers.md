# What a project's servers cost, and what happens when one fails

The programs come from conda-forge, which builds PostgreSQL, MySQL, Redis, MinIO and Garage for the Mac and both Linux processors, and ships their security fixes. PHP# builds none. A server it doesn't have, such as Mercure, is a process whose `cmd` starts it from wherever the project gets it.

## In order, before the program starts

1. The session starts, or is there already.
2. A new data folder is a copy of an empty one, made once on each computer. On APFS and Btrfs the copy shares its blocks.
3. The server listens on 127.0.0.1, at a free port, with a password made for this folder.
4. `sharp` sets the variables, applies the migrations that are missing, and runs the app's `Seeding`.

`sharp` does this while it checks the code, because the last build already knows which servers are needed.

`sharp test` keeps one migrated and filled database, and gives each run a copy of it. The copy is made while the code is checked, and deleted after the run. A changed migration or `Seeding` makes it anew.

Each PostgreSQL that `sharp` starts takes 200 connections and 256 locks for each transaction, because the larger of our web apps locks 650 tables at once in its tests.

## The rules

- **Which servers:** the compiler sees which variable reaches the address of a `SystemPostgresDatabase`, a `SystemMySqlDatabase`, a `SystemSqliteDatabase` or a `RedisConnection`. When it has no value, `sharp` starts that server, or names a file in `.data/` for SQLite, and sets it. Two variables with two users get two addresses of one server. Under `SHARP_ENV=Production` it supplies nothing.
- **How long:** the session ends 30 minutes after the last command and the last connection, or when its folder is gone.
- **Whose rows:** each folder has its own. Tests have servers and a `.data/test/` of their own, and take no server's address from `.env`, so no test meets a developer's rows. An address in the shell is used by tests as today, for CI.
- **`sharp build`** installs only the pinned `sharp` and the packages.
- **A host name:** an app that finds its customer by it is opened at `http://testing.localhost:8080`, which each browser sends to this computer.
- **Tables:** `sharp` migrates a database it supplied. For any other, `sharp database update` stays the developer's call.

## A process

- It is ready when its port answers, and isn't started when the developer gave each value of its `env`.
- `depends-on` runs a task first, such as one that builds the CSS.
- **Keys:** `{{ secret }}` is made once and kept in `.data/`, and `SHARP_KEYS` gets one the same way.
- **What stays on disk:** `.data/` goes with its folder. A server's program that no project used for 30 days is deleted, as is a `sharp`.

## Measured

conda-forge's builds, on a Mac at a load of 40 to 80 and in an empty Debian container on Linux at 64:

- **PostgreSQL 18, with `pgvector`:** installed on the Mac in 4.8 seconds, 132 MB with every library it needs. 22 MB of memory while it runs.
- **PostgreSQL, Mac:** empty folder once 2.8 seconds, start 0.49, a copy of a database 0.27.
- **PostgreSQL, Linux:** empty folder once 3.1 seconds, start 0.11, a copy of a database 0.08.
- **MySQL 9.7, Linux:** empty folder once 7.7 seconds.
- **MySQL 9.6, its maker's build, Mac:** start 0.5 seconds, 251 MB.
- **Redis 8.12, Mac:** its first start 0.8 seconds, 8 MB.
- **MinIO, Mac:** its first start 2.4 seconds, 253 MB.

## How long a run waits

- **The first command after a break** waits for the start: 0.1 to 0.5 seconds for PostgreSQL, less the time of the check beside it.
- **Every later one** starts nothing and stops nothing. A test run waits for its copy only when the copy takes longer than the check.
- **A run whose tests reach no server** waits for none, so 10,001 tests that take 0.48 seconds today take the same.

## When something goes wrong

- **`sharp` is killed.** The session goes on, and ends 30 minutes after the last command and connection.
- **The session is killed.** The next command finds its servers by `.data/`, and takes them over. With no next command, a server ends with the next `sharp` on that computer that finds its session gone.
- **The folder is deleted.** The session sees it within seconds, and ends its servers.
- **`sharp` runs as root, as in a container.** PostgreSQL refuses to, so `sharp` starts it as the user `nobody`. I ran it as that user in the Debian container.
- **`sharp build` and `sharp publish`** leave `.data/` alone, and no image holds it.
- **A new major version of PostgreSQL** can't read the old folder. `sharp database upgrade` keeps the rows, by a dump from the old one into the new, as `encore postgres upgrade` does.
