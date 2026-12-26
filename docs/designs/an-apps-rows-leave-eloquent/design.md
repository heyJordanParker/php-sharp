# An app's rows leave Eloquent for `Sharp.Data`, whatever they store

## Request

The language owner, 12-24:

> okay, finish the laravel move & php# upgrades but orchestrate them effectively without too many useless slices & substeps; our builder agents can take ambitious work

- **"finish the laravel move":** nine things a project's 87 entities store or do have no form in `Sharp.Data`. Each gets one here.
- **"without too many useless slices":** all are one design and one build.

The language owner, 12-26, on revision 4:

> does this track from first principles

Each form answers a fact of the row that `Sharp.Data` can't say today: which class it is, what one column holds, who computes it, what one transaction sees, and when a rule runs. One that only spared a developer a line of SQL is gone.

> WHY are we restoring stuff that the framework's creators ended up not using?

Nothing older than Entity Framework Core 10 is left. The query that refreshed held objects is gone, and `reload` is that version's own call.

> would this or ANY of hte existing ORM shit bottleneck that?

The mapper's cost is a design of its own. `Its cost` holds what these forms add.

> give me CLEAR examples of now vs later […] I own the specimen here & need to know PRECISELY how that changes. And how our API changes.

[rows.md](rows.md) shows each form now and after. [language.md](language.md) holds every rule that changes, and `API` every call.

## Related requests

- **12-14:** "we STILL want the same EF precedent". Every form is Entity Framework Core's, or its deviation is named.
- **11-16:** "discriminator is a terrible term". A row's class is named by `[Tag]` and `[Key]`, as in PHP#'s families.
- **12-08:** "I want complex database operations to fly with rust and higher speeds (not the php era 500 queries)". A family is read with one statement.

## Problem

A developer moves an app from Eloquent, and its classes don't fit. One case: 200 visitors press one link at the same moment, and each visit raises one counter. `Database.transaction` stored 25 of them and gave the other 175 an error, on PostgreSQL with 50 at a time.

### Cause

1. The developer reads `Sharp.Data` against 87 entities, and nine things they store or do have no form.
2. The design that brought `DbContext` its queries and rules took its list from a count of one app's calls. It left `SavedChanges` out by name.

**Root cause:** `Sharp.Data` copies Entity Framework Core one asked-for part at a time. Nobody compared the two whole, so each app that moves finds the next gap.
**Also causes:** revision 4's refusal. It took the moving project's list as the requirement, so it held a part that Entity Framework Core had dropped, and sums that the project can do without.
**Proof:** each of the nine is a part of Entity Framework Core 10.
**Decided by:** the PHP# orchestrator.

## Why

The build checks the app's queries and the rules on its rows only once the rows are PHP#'s.

## Goal

"Are we fucking out of laravel yet?"

## Current state

One class is one table, each settable property is a column, each transaction is serializable, and a rule runs before a save or before the commit. [rows.md](rows.md) shows under each form what a developer writes today.

## Solution

`Sharp.Data` gets the nine forms, and `Precedent.md` lists every part of Entity Framework Core that PHP# leaves out, from each page of its documentation: [left-out.md](left-out.md).

## Ways

| | All of EF Core | SQL by hand | These nine |
| --- | --- | --- | --- |
| "finish the laravel move": each of the 87 entities has a form | yes | no | yes |
| "the same EF precedent" | yes | no | yes |
| nothing its creators stopped using | yes | yes | yes |
| "track from first principles": each part answers a fact of a row | no | yes | yes |
| "make the CORRECT way to do shit the ONLY way" | no | no | yes |
| every call of today stays | yes | yes | yes |

- **All of it** brings `ToList` on untracked rows, lazy loading and three ways to store a family, so one thing has several forms.
- **By hand,** a family of 40 platforms is a `match` in each query, and the build checks none of it.

## User's perspective

- **They can** move each as it stands in their tables.
- **Stays:** every call and every column, but one. A struct with a backing type, as `struct Email : string`, is now one column, as the language stores it everywhere else. An app that has one names the old column: `[Column("email_value")]`.
- **They give up** nothing.

## UX

A developer moves the integrations of their app. They write a class for each platform under one `[Table]`, and `data.integrations.toList()` gives each row as its own class. [rows.md](rows.md) shows it, and the other eight, now and after.

UX.md: none.

## Architecture

```diff
  sharp/mago
    entity_type.rs     refuses a wrong entity class
+     the classes of a family, and their keys and columns
    query_lambda.rs    writes a lambda's SQL
+     is <class of the family>, a struct with a backing type
  Sharp.Data
    EntityModel        what a class stores
+     the classes of its family, each with its own columns
+     which columns the database computes
    DbContext          tracks entities and saves them
+     entry, reload, and the rows that are marked
+     savedChanges after the rows are written, in the same transaction
    Database           runs transactions
+     the isolation of the open one
    System…Database    speaks to one kind of database
+     its interceptors, called when it takes a connection
```

### The language

No keyword, no syntax and no type rule changes. Two things that the compiler reports today compile, and five entities that no table can hold are refused. [language.md](language.md) holds each, with its text.

### Its cost

A request that uses none of the forms runs the same statements as before. `connectionOpened` adds what it runs, which is one statement for each request with row-level security. MySQL reads a computed column back with one more statement, and the others in the same one.

### The five questions

1. **One Precedent?** Entity Framework Core, with the isolation of .NET beneath it. The deviations are listed below.
2. **Does it still hold?** Yes, and it now says what is left out.
3. **From first principles:** a row's class and a computed value are stored once, in the row. What a transaction sees is one word on the transaction. What a save changed is known once, by the save.
4. **Does today's Architecture support it?** Yes. `EntityModel` already gives one property several columns by its case.
5. **One call for each action?** Yes. `transaction` is the one call for each isolation, a snapshot included.

No Decision is added.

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
+ - A PHP# developer can store several classes in one table, and read each row as its own class. (not built)
+ - A PHP# developer can store a value type in one column. (not built)
+ - A PHP# developer can read a value that the database computes. (not built)
+ - A PHP# developer can keep a property out of the database. (not built)
  - A PHP# developer can run a rule on every save, and refuse the save.
+ - A PHP# developer can run a rule on what a save stored, and save again. (not built)
+ - A PHP# developer can run the rules of a row that has no changed column. (not built)
+ - A PHP# developer can read a saved row again, after the database changed it. (not built)
  - A PHP# developer can check the final state of a transaction, and refuse the commit.
  - A PHP# developer can start a checked query from SQL of their own.
  - A PHP# developer can see what a save changes.
+ - A PHP# developer can let many calls change one row at the same time. (not built)
+ - A PHP# developer can answer a whole read from one moment of the database. (not built)
+ - A PHP# developer can set a value on a request's connection. (not built)
```

### Precedent

Entity Framework Core 10. The lines of `Precedent.md` that change, where the others stay:

```diff
- - `[ToJson]` is an attribute, because the compiler and `sharp migrations add` read a class without running the app. There it is a call in `OnModelCreating`.
+ - `[ToJson]` and `[ComputedColumnSql]` are attributes, because the compiler and `sharp migrations add` read a class without running the app. There each is a call in `OnModelCreating`.
+ - `[Tag]` and `[Key]` name the classes of one table, as they name every family. There it is `HasDiscriminator`.
+ - Two classes of a family that name a property alike share its column. There each gets a column of its own.
+ - A struct with a backing type is stored as its value. There it is `HasConversion`.
+ - `savedChanges` runs inside the transaction, takes what that save changed, and doesn't run after an empty save. There it always runs.
+ - A row set to `Modified` writes only the columns that differ. There it writes every column.
+ - `connectionOpened` runs once for each scope, because a `Database` keeps its connection for the scope. There a connection opens for each operation.
+ - `reload` of a row that is gone throws. There the object becomes detached, a state that PHP# has not.
+
+ ## Left out                              the text of left-out.md

+ A transaction inside another copies .NET's `TransactionScope`.
```

### API

```diff
  Database: query, queryFirst, scalar, execute, page
- Database: async T transaction<T>(Function<Async<T>() uses Database, Events, Clock> body)
+ Database: async T transaction<T>(Function<Async<T>() uses Database, Events, Clock> body, IsolationLevel? isolation = null)
+ enum IsolationLevel: ReadCommitted, Snapshot, Serializable
  PostgresDatabase: listen, wait
- SystemPostgresDatabase, SystemMySqlDatabase (string connection, string? user = null, string? password = null)
+ SystemPostgresDatabase, SystemMySqlDatabase (…, List<DbConnectionInterceptor> interceptors = [])
  SystemSqliteDatabase
+ interface DbConnectionInterceptor
+   async void connectionOpened(Database database) uses Database
```

```diff
  DbContext: set<T>, saveChanges, onModelCreating, entries<T>
+ DbContext: EntityEntry<T> entry<T>(T entity)
  EntityEntry<T>: entity, property, properties
- EntityEntry<T>: state { get; }
+ EntityEntry<T>: state { get; set; }     Added adds it, Deleted removes it, Unchanged takes its values as stored
+ EntityEntry<T>: async void reload()
  PropertyEntry<V>: property, originalValue, isModified
  interface SaveChangesInterceptor : Interceptor
    async void savingChanges(DbContext context) uses Database, Events, Clock
+   async void savedChanges(DbContext context, TransactionChanges changes) uses Database, Events, Clock    an empty default body
  interface DbTransactionInterceptor : Interceptor
    async void transactionCommitting(DbContext context, TransactionChanges changes) uses Database, Events, Clock
  TransactionChanges.entries<T>
```

```diff
  [Table] [Key] [PrimaryKey] [ForeignKey] [InverseProperty] [Index] [MaxLength] [OnDelete] [Column] [ToJson]
+ [NotMapped]
+ [ComputedColumnSql(string sql)]
+ [Tag] of Sharp on a class with [Table], and [Key] of Sharp on each class below it
```

These stay:

```text
DbSet<T>: filter, sortedBy, sortedByDescending, include, take, skip, ignoreQueryFilters, fromSql
DbSet<T>: add, remove, toList, first, firstOrNull, count, page, any
DbSet<T>: executeUpdate, executeDelete, executeUpsert
UpdateSetters, UpsertMatchBuilder, UpsertBuilder, UpsertUpdateBuilder
ModelBuilder, EntityTypeBuilder, Expression, EntityState, DeleteBehavior, ReferentialAction
Page, Notification, SaveChangesError
Migration, MigrationBuilder, TableBuilder, Migrations, MigrateOptions, MigrationsScaffolder, Snapshot
Cache, SystemCache, RedisCache, RedisConnection, Locks, SystemLocks, RedisLocks, LockTakenError
```

What throws:

```text
a transaction that names another isolation than the open one     InvalidOperationException
reload of a row that is gone                                     InvalidOperationException
saveChanges by savingChanges or transactionCommitting            InvalidOperationException, as today
a row whose tag names no class of the family                     FormatException
```

- A value the app gives a computed column is never written.
- `sharp migrations add` writes a family's one table, with the tag's column and every class's columns, and a computed column with its SQL, stored.
- On SQLite, each isolation runs as serializable, because one writer at a time is all it has.

### Depends on

- What it uses today.

## sharp/mago, `sharp/mago`

### Capabilities

No line changes. The forms are the library's, and the compiler checks them:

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
  - A PHP# developer can rename a declaration and every use of it.
```

### Precedent

`Precedent.md` stays.

### API

No command, setting or file changes. The new compile errors are those of [language.md](language.md).

```diff
  - The commands `sharp --help` lists.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

### Depends on

Nothing new.

## Related work

Decisions: `docs/decisions/094-reflection-calls-and-sets-members.md` names a member by a value, and stays.

Designs: `an-app-keeps-its-records-in-dbcontext/design.md` brought the queries and rules, and `transactionCommitting` still judges the final state. `a-row-is-added-or-changed/design.md` brought `executeUpsert`. `php-leaves-the-compiler/design.md` moves the library into the native build, where each form works as well.

The pool of connections is built first. It is a bug fix that makes each connection the process's, and `connectionOpened` stands on it.

Other projects: none.

## Overlaps

None.

## Verification

Each form has its `[Test]`s in the library, on SQLite, MySQL and PostgreSQL where the database has it. [rows.md](rows.md) lists them under `How each is tested`.

## Done when

- The code of `rows.md` builds, and its tests pass on the three databases: `sharp test`.
- `sharp migrations add` on it writes one table for the family, and no second migration after it.
- 200 writers of one row, 50 at a time, that each read it before they lock and reload it, are all stored at `ReadCommitted`. Today 25 are at serializable.
- The project that moves finds a form or a line of `Left out` for each of its 87 entities.

## Revisions

5. Nine forms, each now and after. The refreshing query, `readTransaction` and the sums are gone. `reload` is back, and `Snapshot` is an isolation.
4. A query keeps the app's value for a column that another call changed too.
3. A query brings a row's newest values. Sums. The list of what is left out.
2. A saved row is read again.
1. First version.
