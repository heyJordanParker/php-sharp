# A PHP# developer adds a row, or changes the one that is there, in one checked call

## Request

The language owner, 12-25:

> check if we have insert OR update & if it makes sense to have this. if MODERN frameworks have this.

- `Sharp.Data` has none. Prisma has `upsert`, Drizzle `onConflictDoUpdate`, and Entity Framework Core has accepted `ExecuteUpsert` for version 12.

> it seems like a very handy thing & not having it because "our precedent doesn't" despite it being useful seems silly

- `executeUpsert`, with the shape Entity Framework Core designed for it.

> propose

- This design, then its Proposal.

## Related requests

- **12-14:** "we STILL want the same EF precedent". The call is EF's own.
- **12-24**, on the six forms of `Sharp.Data`: "Okay, sort that out & build it". This is a seventh, in the same style.
- **12-08:** "I want complex database operations to fly". Many rows are one statement.

## Problem

An app counts the visits of a page for each day. The first visit of a day adds a row, and every later one changes it. `Sharp.Data` can't say that, so the developer writes `INSERT … ON CONFLICT` as text, which the build can't check, and writes it again for MySQL. One app does it in five places. Loading the row first and then adding it fails when two visits come at once.

## Why

A renamed column stops the build and not a customer's visit, and no visit is lost.

## Goal

none

## Current state

`add` with `saveChanges` always inserts. `executeUpdate` changes only rows that are there.

## Solution

`executeUpsert` takes rows and the key that tells them apart. A row whose key is new is added. One whose key is there is changed as the call says, or left alone.

## User's perspective

- **They can** add or change rows in one call that the build checks, on all three databases.
- **They no longer** write that SQL as text.
- **Stays:** every call `Sharp.Data` has.
- **They give up** nothing.

## UX

```csharp
// Count a visit. Two at once count as two.
await data.dailyVisits.executeUpsert(
    [new DailyVisits(page: page.id, day: today, visits: 1)],
    key: row => [row.page, row.day],
    whenMatched: change => change.set(row => row.visits, (old, added) => old.visits + added.visits),
);

// Save settings by their primary key. Every other column takes the new value.
await data.settings.executeUpsert(settings);

// Handle a webhook once. 0 says it was here before.
const isNew = await data.webhooks.executeUpsert(
    [new Webhook(id: event.id)],
    whenMatched: change => change.doNothing(),
) == 1;
```

1. A key that no primary key or unique index holds is a compile error: "`DailyVisits` has no unique index on `page` and `day`, so the database can't tell which row is there. Add `[Index("page", isUnique: true, additionalProperties: ["day"])]`."
2. A wrong column, or a value of the wrong type, is the compile error that `executeUpdate` gives today.

UX.md: none, because the Module's User meets code only.

## Architecture

```diff
  sharp/mago
    query_lambda.rs   writes a lambda's SQL
+     a lambda of two rows, the one that is there and the added one
+     a key of one or several columns, checked against the class's unique indexes
  Sharp.Data
    DbSet             what a developer asks for
+     executeUpsert
    Query             its SQL
+     PostgreSQL, SQLite   INSERT … ON CONFLICT (key) DO UPDATE SET … WHERE the class's filter, or DO NOTHING
+     MySQL                INSERT … AS added ON DUPLICATE KEY UPDATE column = IF(the class's filter, new, old)
```

- **A class's own filter holds.** A row that `hasQueryFilter` hides is never changed, so one company's save can't reach another's row.
- **It gives how many rows it added or changed.** MySQL counts a changed row twice, and says in the same answer how many it changed, so one subtraction gives the number. Run on MySQL 8.4 and SQLite 3.54 with four rows, one of them hidden by a filter, both gave 3.
- **On MySQL any unique index decides,** and not only the key. So a class with a second unique index throws there before any SQL runs. A primary key that the database fills in is no second one.
- **Many rows** go in as few statements as the database's limit on values allows, in one transaction.
- **Cost:** none for a call that exists.

The five questions:

1. One Precedent, Entity Framework Core.
2. It holds. Version 12 will have the same call.
3. A unique index is stored once, in the class. The call names it, and the database decides.
4. `executeUpdate` has the setters and the lambdas that this needs.
5. One call. What happens to a row that is there is its argument.

**Left out:** giving the rows back, a condition on the change, and `MERGE`, which EF has as calls of their own. No one asked for them.

No Decision is added.

## Sharp.Data, `sharp/composer/library/Sharp/Data`

### Capabilities

```diff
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
+ - A PHP# developer can add rows, and change the ones that are there, in one statement. (not built)
  - A PHP# developer can put a condition on every read of a class.
  - A PHP# developer can store a list or an object inside a row.
  - A PHP# developer can store which case an object is in, with that case's own values.
  - A PHP# developer can run a rule on every save, and refuse the save.
  - A PHP# developer can check the final state of a transaction, and refuse the commit.
  - A PHP# developer can start a checked query from SQL of their own.
  - A PHP# developer can see what a save changes.
```

### Precedent

```diff
  # Sharp.Data

  Entity Framework Core 10, for `DbContext` and everything it reaches.

  Deviations:
  - A column picked at run time is `property.get(entity)`, and a filter's name is a case of an enum. There both are strings.
  - `[ToJson]` is an attribute, because the compiler and `sharp migrations add` read a class without running the app. There it is a call in `OnModelCreating`.
  - A property that holds one of several cases is stored as a class hierarchy in one table is there.
  - `transactionCommitting` takes every change of the transaction as `TransactionChanges`. There each save clears the changes, and the event data doesn't hold them.
  - Code after the commit listens to an event. There it is `TransactionCommitted`.
  - `fromSql` takes its values as a list, as `Database.query` does. There it takes an interpolated string.
+ - `executeUpsert` is Entity Framework Core 12's, from its design, since 10 has none. Its two builders are two named arguments, `key` and `whenMatched`, and the build checks the key.

  A `Regex` in a lambda follows the database's own rules, as there.

  `Cache` copies ASP.NET Core's `HybridCache`, and `Locks` Laravel's database locks.
```

### API

```diff
  DbSet<T>: filter, sortedBy, sortedByDescending, include, take, skip
  DbSet<T>: add, remove, toList, first, firstOrNull, count, page, any
  DbSet<T>: executeUpdate, executeDelete, ignoreQueryFilters, fromSql
+ async int executeUpsert(
+     List<T> rows,
+     Expression<Function<Any(T)>>? key = null,                              the primary key
+     Function<UpsertSetters<T>(UpsertSetters<T>)>? whenMatched = null,      every other column takes the new value
+ )
+ UpsertSetters<T>.set<V>(Expression<Function<V(T)>> property, Expression<Function<V(T, T)>> value)
+ UpsertSetters<T>.doNothing()
```

Every other type of the Module stays as it is. What throws:

```text
executeUpsert after filter, take, skip, include or fromSql    InvalidOperationException
set and doNothing in one whenMatched                          InvalidOperationException
on MySQL, a class with a unique index besides the key         InvalidOperationException
```

It runs no interceptor and changes no tracked entity, as `executeUpdate`. An empty list runs no SQL and gives 0. A key that the database fills in and the row leaves unset is not sent, as with `add`.

### Depends on

- What it uses today.

## sharp/mago, `sharp/mago`

### Capabilities

No line changes. The call is the library's, and the compiler checks it:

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

`Precedent.md` stays.

### API

No command, setting or file changes.

```diff
  - The commands `sharp --help` lists.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

### Depends on

- What it uses today.

## Related work

Decisions: none.

Designs:

- `an-app-keeps-its-records-in-dbcontext/design.md`: it left `upsert` out, because Entity Framework Core 10 has none. This replaces that line, and builds on its `executeUpdate`.

## Overlaps

none

## Plan

1. The key, the two-row lambda and the SQL of the three databases, in one push.

## Verification

- `sharp/bin/test` runs the three calls of `## UX` on SQLite, MySQL and PostgreSQL, with a row that is new, one that is there, and one that the class's filter hides.

## Done when

- 20 processes that each count 50 visits of one page at once leave 1,000, on all three databases.
- `executeUpsert` of four rows, one new, two changed and one hidden, gives 3 on all three.
- A key without a unique index stops the build with the message of `## UX`.
- 1,000 rows on PostgreSQL take one statement.

## Revisions

- 1: the first.
