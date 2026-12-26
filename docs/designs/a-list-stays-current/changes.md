# How a server hears of each change

- **PostgreSQL** sends logical replication. `sharp migrations add` writes the publication with the tables that live lists read, and `REPLICA IDENTITY FULL` for them, which puts the old row in the stream.
- **MySQL** sends its binary log. Its default holds the old row.
- **SQLite** has no stream, so `sharp migrations add` writes one. A trigger on each of those tables adds the old and the new row to the table `_changes`, which keeps the newest 10,000. The operating system tells the server that the file was written, by inotify or kqueue. The server then takes SQLite's write lock once, so the commit is finished, and reads what was added. It asks nothing between commits.

**No change is missed:**

- The stream starts before a list's first query.
- After a lost connection, or when `_changes` no longer holds the last row read, every open list runs once.
- Changes that come while a query runs lead to one more run, never to a queue.

**A dead server leaves nothing behind.** Its replication slot is temporary, so PostgreSQL drops it with the connection. `sharp database update` stops with the setting's name when the stream is off, so no visitor meets it.
