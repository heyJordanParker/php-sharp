# A list stays current while somebody reads it, whoever changes its rows

## Request

12-26, on a proposed live list that asked the database again every two seconds:

> How would you fix my objections?
> Systemically & from first principles and following our precedent?
>
> we want EXTREME performance here.

- The database tells the app which row changed, and only a list that the row belonged to or belongs to runs again.

> Just update the proposal so it's clean, fast & tracks from first principles

- A change is known in one place, the database. The app listens there, and asks nothing between changes.

## Related requests

- **12-25:** "I'm ASKING HOW DOES IT STAND BETWEEN THE OTHER UFKCING UPDATE TYPES." A list that stays current is one of the three, and `one-method-answers-every-client` sends it to every client.
- **12-23:** "I WANT RAW SPEED".

## Problem

A shop's staff keep the open orders on a screen. When a colleague pays an order, the screen still shows it as open. Today a developer can only ask the database again on a timer. 1,000 open screens then send 500 queries a second when nothing changes, and each screen is up to two seconds late.

### Cause

1. A developer loops over a query and a sleep, because no call says that a query's answer changed.
2. `Sharp.Data` copied Entity Framework Core, which reads a database only when the app asks.

**Root cause:** `Sharp.Data` treats a query as one answer. The database's own notice of each change is open to an app only as PostgreSQL's `NOTIFY`, which somebody has to send.
**Also causes:** nothing found on the Board or in the other designs.
**Proof:** `Sharp.Data`'s list of calls, and the arithmetic of 1,000 screens at two seconds.
**Decided by:** the language owner.

## Why

A screen that is always right needs no reload, and the database does no work for it while nothing happens.

## Goal

"full stack apps on php# natively"

## Current state

- `toList()` gives one answer.
- `PostgresDatabase.listen` and `wait` give a notification that the app itself sent.

## Solution

`toLiveList()` gives the list, and gives it again after each change to one of its rows. The database's own change stream gives each changed row as it was and as it is, so it doesn't matter who changed it.

## User's perspective

- **They can** keep a list current with one call.
- **They no longer** write a loop, a timer or a notification.
- **They set up** the change stream once. PostgreSQL needs `wal_level = logical` and a database user with `REPLICATION`. MySQL needs the right `REPLICATION SLAVE`. SQLite needs nothing.
- **Stays:** every call of today.

## UX

```sharp title="app/Orders/OrderDesk.sharp"
public AsyncIterable<List<Order>> live(OrderSearch search) =>
    this.data.orders
        .filter(order => order.customer.startsWith(search.text))
        .sortedByDescending(order => order.id)
        .take(50)
        .toLiveList();
```

1. A colleague pays Ada's order in the app, or an accountant changes it with SQL.
2. Each open list for "Ada" gets its new value. A list for "Mia" runs no query.

UX.md: none, because the User meets code only.

## Architecture

```text
the database's change stream      each committed row, as it was and as it is, whoever wrote it
   | one connection for each server process
   v
the open lists of that table      found by the values their conditions compare
   | the row met the condition before the change, or meets it now
   v
that query, once                  for every open list with the same query and values
   | its answer differs from the last
   v
one JSON value, written once      the same bytes to every connection
```

### Which list runs again

**A list runs again when a changed row met its condition before the change, or meets it after.** This is Convex's rule: a query runs again when a write falls in what it read.

- **A later page** is covered. When order 3 is paid, it met "open" before, so the list of open orders 51 to 100 runs again, and so does the first page.
- **A condition on a related table, or a list with `include`,** runs again after a change to any table it reads.
- **What the database compares in its own way counts as met.** The server compares numbers, times, booleans, enum cases and bytewise text itself. It doesn't compare a regex, an order of text, or text under a collation such as MySQL's default, where "ada" equals "Ada". The rest of the condition still decides, such as the company. So a list can run once too often, and never too seldom.
- **A delete that cascades:** MySQL 8.4 doesn't write the deleted children to its log. So a delete in a table runs each open list of the tables that cascade from it, on MySQL alone. PostgreSQL and SQLite report each deleted child.

### How a changed row finds its lists

Lists that differ only in their values share one query. The server looks up the row's own values: by hash for `==`, and by each prefix of the text for `startsWith`. Every other comparison is tried for each list that is left. A row that belongs to no list costs one lookup.

### Where the changes come from

- **PostgreSQL** sends logical replication, and **MySQL** its binary log.
- **SQLite** has no stream, so a trigger on each table that a live list reads adds the old and the new row to the table `_changes`. The operating system tells the server that the file was written, so nothing asks on a timer.
- **No change is missed.** After a lost connection, every open list runs once.

`changes.md` has how each database is set up and read.

### What it costs

- **Finding a changed row's lists takes 1 to 2 µs,** with 10,000 or 100,000 different lists open. A search for a text anywhere is tried for each list, 62 µs for 10,000.
- **One thread read up to 73,000 changes a second,** more than PostgreSQL wrote with each commit on disk. At 4,500 changes and 4,400 queries a second, the server used 24% of one processor.
- **A new list is there 6 to 10 ms after the commit** at the median.
- **PostgreSQL's processor time for an update stays the same.** SQLite's goes from 7 to 15 µs.

**The limit:** every server process reads every change of those tables, so a second server adds room for open lists and none for changes.

`measured.md` has each run.

The five questions:

1. Entity Framework Core for the calls, and Convex for what a live list does, as `### Precedent` says.
2. It holds for the whole Module.
3. One fact: a changed row, before and after. The database holds it.
4. No. `Sharp.Data` has no connection that listens, so it gets one for each server process.
5. Yes: `toList` for one answer, `toLiveList` for each.

```diff title="docs/decisions/118-the-database-tells-what-changed.md"
+A live list reads the database's own change stream, because only the database sees every change: another server's, another program's, and SQL written by hand. The app needs that stream turned on once. A list runs again when a changed row met its condition before the change or meets it after, and a comparison only the database can make counts as met.
+Rejected: a query on a timer, which costs a query for each open list and is late by its interval. The app's own saves as the source, which miss every other writer. A trigger with `NOTIFY`, which took PostgreSQL from 4,787 updates a second to 283. The keys a list shows in place of the old row, which leave a later page wrong.
```


## Sharp.Data, `sharp/composer/library/Sharp/Data`

### Capabilities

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
+- A PHP# developer can have a list that stays current while somebody reads it, whoever changes its rows. (not built)
```

### Precedent

Entity Framework Core 10, as today.

- Deviation: `toLiveList` stands beside `toList`, and behaves as a Convex query does <- .NET tells an app that a query's answer changed only for SQL Server, with `SqlDependency`. Convex keeps what each open query read, and runs it again when a write falls in that.
- Deviation from Convex: the server learns of a write from the database's change stream, and keeps the query's condition in place of index ranges <- Convex is its own database, and every write passes through it. Here other programs write too.

Meteor, which reads MongoDB's log the same way, compares a changed row with the keys a list shows. So it refuses `skip` there, and this copies Convex instead.

### API

```diff
 DbSet: filter, sortedBy, sortedByDescending, include, take, skip, add, remove, toList, first, firstOrNull,
        count, page, any, executeUpdate, executeDelete, executeUpsert, ignoreQueryFilters, fromSql
+DbSet.toLiveList(): AsyncIterable<List<T>>
 DbContext: set, saveChanges, onModelCreating, entries
 Database, PostgresDatabase, Migrations, Cache, Locks and their types, as today
```

- **`toLiveList()`** gives the list at once, and again each time it differs. It takes every call `toList` takes before it. A list started with `fromSql` is refused by the build, because no condition says which rows it reads.
- **Each reader waits on nothing.** One that reads slower than the changes gets the newest list, never a queue of old ones.

### Depends on

- The database drivers.
- Open connections that hold no processor, for a server with more open lists than processors. It is a task of its own, and `toLiveList` works in a program without it.

## sharp, `sharp/mago`

### Capabilities

```diff
 # Capabilities
 
 ## Projects and packages
 - A developer can install PHP# with one command.
 - A PHP# developer can create a web project in the one shape: app/, tests/ and sharp.toml.
 - A PHP# developer can create a console project in the one shape: app/, tests/ and sharp.toml.
 - A PHP# developer can set a project's name, version, namespace and excluded paths in sharp.toml.
 - A PHP# developer can set the web server in sharp.toml.
 - A PHP# developer can set the extension hosts in sharp.toml.
 - A PHP# developer can write checks of their own, which run in every build.
 - A PHP# developer can name any class, method, property or enum case of the app in a check, and a rename that forgets the check stops the build.
 - A PHP# developer can move a composer.json project to a sharp.toml, once.
 - A PHP# developer can list a project's packages in a composer.json beside sharp.toml.
 - A PHP# developer can pin each package's version in composer.lock.
 - A PHP# developer can install a project's packages.
 - A PHP# developer can require a package and install it.
 - A PHP# developer can use any Composer repository.
 - A PHP# developer can run Composer plugins and scripts.
 - A PHP# developer can set which package versions are stable enough.
 - A PHP# developer can declare which packages a project conflicts with, replaces or provides.
 - A PHP# developer can list a project's packages in sharp.toml, and the packages of one feature alone.
 - A PHP# developer can take a package from a registry, a git repository, a folder or an archive.
 - A PHP# developer can choose the registries and their order, and pin a package to one of them.
 - A PHP# developer can limit the version of a package the project doesn't list.
 - A PHP# developer can force the version of a package, whatever another package asks for.
 - A PHP# developer can hold back new releases, allow prereleases, or test the oldest allowed versions.
 - A PHP# developer can trust that no version with a known vulnerability is picked, unless the project lists it.
 - A PHP# developer can restore the exact files sharp.lock pins, offline once they are cached.
 - A PHP# developer can remove and update a package.
 - A PHP# developer can list the packages, the outdated ones and the vulnerable ones.
 - A PHP# developer can see why a package is installed.
 - A PHP# developer can keep a registry's login outside the project.
 - A PHP# developer can keep several projects in one repository under one sharp.lock.
 - A PHP# developer can build, test, format and restore all of them at once.
 - A PHP# developer can use one project of a workspace from another.
 - A PHP# developer can write a library, whose public classes need no user in its own project.
 - A PHP# developer can install a library that has only a sharp.toml from a folder, git or an archive.
 - A PHP# developer can run every command from any folder inside a project.
 - A PHP# developer can split sharp.toml across several files.
 
 ## Build
 - A PHP# developer can check a project.
 - A PHP# developer can check a file's text before it is saved, and see what it breaks in other files. (not built)
 - A PHP# developer can see the line of code each error is about.
 - A PHP# developer can state what a method or a constructor takes.
 - A PHP# developer can have the build refuse each call that doesn't show it meets that condition.
 - A PHP# developer can have a project's laws proven.
 - A PHP# developer can see the smallest value tried that breaks a law. (not built)
 - A PHP# developer can have the build refuse a method that reads a table and then writes it outside a transaction. (not built)
 - A PHP# developer can compile a project.
 - A PHP# developer can have a project checked and compiled again after each save.
 - A PHP# developer can format a project.
 - A PHP# developer can apply a project's fixes.
 - A PHP# developer can publish a project with only what the runtime reads.
 - A PHP# developer can publish an app as a container image, with no Dockerfile and no Docker.
 - A PHP# developer can push that image to a registry with the login Docker already keeps.
 - A PHP# developer can write that image to a file, or load it into a running Docker or Podman.
 - A PHP# developer can publish one image for several processor types.
 - A PHP# developer can set an image's name, tags, base image, ports, variables, labels and user in sharp.toml.
 - A PHP# developer can convert PHP files into PHP# files.
 - A PHP# developer can move a class into another namespace.
 - A PHP# developer can move every class of a namespace into another namespace.
 
 ## Run and test
 - A PHP# developer can build a project and run it.
 - A PHP# developer can choose the URL a web project listens on.
 - A PHP# developer can run the last build without building again.
 - A PHP# developer can run a lone file with no project around it.
 - A PHP# developer can keep a project running and restart it when a file changes.
 - A PHP# developer can run the tests an edit can reach, and see how many it skipped.
 - A PHP# developer can run all of a project's tests.
 - A PHP# developer can see each failed test with its place, both values and what it printed.
 - A PHP# developer can have a test that never ends stopped, failed and named.
 - A PHP# developer can test an app against a real database or server.
 - A PHP# developer can be sure a test reaches nothing real that its test module doesn't bind.
 - A PHP# developer can have a test of two calls at once run in every order the calls can take. (not built)
 - A PHP# developer can make an outside service fail in a test. (not built)
 - A PHP# developer can have a test with a parameter run on many values that meet its `when` condition, and see the smallest value that fails. (not built)
 - A PHP# developer can run a list's map or filter on every core.
 - A PHP# developer can run a task from sharp.toml, after the tasks it depends on.
 - A PHP# developer can give a task arguments, with defaults and a list of allowed values.
 - A PHP# developer can set a task's folder and its environment variables.
 - A PHP# developer can run any installed package's program in a task, test-only packages included.
 - A PHP# developer can skip a task when nothing it reads or writes changed.
 - A PHP# developer can list the project's tasks with their descriptions.
 
 ## Data
 - A PHP# developer can add an empty migration.
 - A PHP# developer can apply a project's pending migrations.
 - A PHP# developer can print a key for the key ring SHARP_KEYS.
 
 ## Inspect
 - A PHP# developer can see a file's syntax tree.
 - A developer can write a highlighter from what each word of a file is.
 - A PHP# developer can see a file's outline.
 - A PHP# developer can see what a declaration is, by its name, and every use of it.
 - A PHP# developer can draw a machine's graph.
 - A PHP# developer can check the effects a project declares against what its tests ran.
 - A PHP# developer can inspect the configured extensions.
 - A PHP# developer can list the files sharp processes.
 - A PHP# developer can get shell completions.
```

### Precedent

unchanged

### API

```diff
 - The commands `sharp --help` lists.
 - sharp.toml, the project's settings.
 - .sharp/, the compiled project the runtime reads.
```

### Depends on

unchanged

## Related work

Decisions: none on this. Designs: `one-method-answers-every-client` sends a live list over every protocol. `an-app-keeps-its-records-in-dbcontext` holds the calls that stand before `toLiveList`.

## Overlaps

- `PostgresDatabase.listen` stays for a message that an app sends on purpose.

## Verification

- A live list gives its new value after a change by the app, by `psql`, by `executeUpdate` and by a second server, on PostgreSQL, MySQL and SQLite. A change to a row that is in none of the open lists runs none of their queries, by the database's own log. 300 equal lists run one.
- The second page of open orders is right after an order of the first page is paid. On MySQL, a list of orders is right after their customer is deleted, and a search for "ada" shows a new order of "Ada".
- On SQLite with no writes, a server with 1,000 open lists reads the file zero times in 10 seconds.
- With 10,000 different open lists, a server keeps up with 4,000 changes a second on under half a processor.
- With the change stream read, 32 clients update at least 95% as many rows a second as without it, on PostgreSQL and MySQL.
- A server that is killed leaves no replication slot behind.
- `sharp database update` on a database without the stream stops, and names the setting.

## Done when

- The checks above pass on the `sharp` its CI run built.

## Revisions

- 1: the first.
- 2: a list runs again by the row before and after its change, SQLite needs no timer, the matching is measured, and Convex is the Precedent.
