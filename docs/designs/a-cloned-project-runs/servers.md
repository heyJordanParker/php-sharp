# How each server starts, and what it costs

PHP#'s release builds each server from its own source, as it builds its other C libraries, for the Mac and both Linux processors. A ready build of PostgreSQL that I tried didn't start on Linux, because it wanted libraries that weren't there. PostgreSQL 18.6 from source took 40 seconds to build on 32 cores, and is 6.4 MB to download.

## In order, before the program starts

1. The data folder is a copy of an empty one, made once on each computer. On APFS and Btrfs the copy shares its blocks.
2. The server listens on a socket in a private folder with a short name, because a socket's path has at most 104 characters.
3. `sharp` sets the variable to the address of that socket, and applies the migrations that are missing.
4. The last command of the folder to end stops it. A lock file in `.data/` counts them.

`sharp` starts the server while it checks the code, because the last build already knows that one is needed.

## Measured

A Mac at a load of 30 to 200, and Linux with 32 cores at 60:

- **PostgreSQL, Mac:** start 0.15 seconds, stop 0.13, 22 MB.
- **PostgreSQL, Linux:** empty folder 0.27, copy 0.14, start 0.10, stop 0.80, 21 MB.
- **A new test database from a migrated one:** 44 milliseconds on Linux, 62 to 78 on the Mac.
- **MySQL 9.6, Mac:** empty folder 3.5 seconds once, copy 0.05, start 0.5, stop 1.0, 251 MB. The download is 170 MB.
- **Valkey 8.1, Linux:** 6.6 MB while it runs, and a program of 3.4 MB. It is the free Redis.

30 worktrees that all run PostgreSQL hold about 0.7 GB.

## When something goes wrong

- **`sharp` is killed.** The server runs on until the next command there, which takes it over, or until the folder is gone. PostgreSQL ended by itself 5 to 10 seconds after its folder was deleted. MySQL and Valkey don't look, so the next `sharp` on that computer ends one whose folder is gone.
- **`sharp` runs as root, as in a container.** PostgreSQL refuses to. `sharp` starts it as the user `nobody`, which I tried on Linux.
- **The socket's folder** is removed by the next start when its server is gone.
- **`sharp build` and `sharp publish`** leave `.data/` alone, and no image holds it.
- **An extension the build lacks,** such as `pgvector`: the project uses an address of its own, as today.
- **A new major version of PostgreSQL** can't read the old folder. `sharp update postgres` keeps the rows, by a dump from the old one into the new.
