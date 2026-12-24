# An app that leaves Eloquent keeps its queries and its rules on save in `DbContext`

## Request

The Architect, 12-24:

> okay, finish the laravel move & php# upgrades but orchestrate them effectively without too many useless slices & substeps; our builder agents can take ambitious work

- **"finish the laravel move":** six things a project's records do in Eloquent get a form in `Sharp.Data`.
- **"without too many useless slices":** all six are one design and one build.

The six, as that project's orchestrator counted them, and the form of each:

```text
1. A query built at run time                       A list that picks its columns
2. A condition on related rows, 146 calls          Orders that hold a paid line
3. A change to rows by a condition, 14 counters    The last lamp
4. A condition every read of a class carries       One Tenant's rows
5. A JSON property, or one case of several         A status with its own fields
6. Code that runs on a save, 41 pieces             A rule on save, on the final state
```

## Related requests

- **12-14:** "we STILL want the same EF precedent". Every form is Entity Framework Core's, or its deviation is named.
- **12-14:** "I want a php# native way to do this, which allows agents to build maintainable files & LEVERAGE the rest of the language." Conditions are ordinary PHP# lambdas.
- **12-08:** "I want complex database operations to fly with rust and higher speeds (not the php era 500 queries)". Each form is one statement.
- **11-19:** "also make sure we're not hardcoding JSON as anything special to the langauge - it's just a format." JSON is an attribute of the library.
- **11-19:** "didn't we have rules to prevent magic strings from being copy & pasted around the code?" No form names anything by a string.
- **11-16:** "discriminator is a terrible term". The design uses PHP#'s own `[Tag]` and `[Key]`.
- **12-24**, on the Proposal: "this is sensible".

## Problem

A developer can't move an app's records from Eloquent to `DbContext`, because six things their queries do have no form there.

One case: an app takes one from a stock only while some is left, with one `UPDATE … SET stock = stock - 1 WHERE stock > 0`. `DbContext` has only load, change and save, or SQL as text.

A second fault stands in the same code. On 0.24.178, a save of 1,000 new rows took 1.5 s and one of 4,000 took 15.5 s, on SQLite in memory.

## Why

The compiler checks an app's queries, and every save passes the app's rules.

## Goal

"Are we fucking out of laravel yet?", the exit of a project from Laravel.

## Current state

- `filter` takes comparisons of the entity's own columns. A relation in it is a compile error.
- A row changes only by loading it and calling `saveChanges`, and nothing else runs on a save.
- A struct property is one column for each field. A `List<string>` property is left out of the table with no error.

## Solution

`Sharp.Data` gets the parts of Entity Framework Core it left out, written as ordinary PHP#.

## User's perspective

- **They can** write each of the six as checked PHP#, and start a query from their own SQL when a lambda can't say it.
- **Stays:** every call `Sharp.Data` has today.
- **They give up** nothing. A `List<string>` property now needs `[ToJson]` to build.

## UX

The shop of [prototype/shop.md](prototype/shop.md) shows each form in full:

- **A list that picks its columns:** one generic method searches the rows of any class. It takes `Property` values, also of a related row, and a `Regex`. No text of a request reaches the SQL.
- **Orders that hold a paid line:** `order.lines.any(line => line.paid)`.
- **The last lamp:** `filter(…).executeUpdate(…)` changes the rows in one statement and gives how many.
- **One Tenant's rows:** the context declares the filter once, and a read leaves it out by its name.
- **A status with its own fields:** the case and each of its fields have a column. `[ToJson]` stores any other value in one column, and a lambda reads inside it.
- **A rule on save:** a class of the app sees what each entity held before. It can change it, write other rows, or throw. A rule on the final state runs once, right before the commit.

The build gives one new error, which names the fix.

## Architecture

```diff
  sharp/mago
    query_lambda.rs   writes a lambda's SQL
+     any, all and isEmpty of a relation   -> EXISTS (…)
+     a column of a related row            -> (SELECT … WHERE its key = …)
+     any and all of a captured list       -> its condition for each item, at run time
+     property.get(entity)                 -> that property's column, at run time
+     the entity may be a type parameter, read by a Property alone
+     regex.matches(column)                -> ~, REGEXP_LIKE, or SQLite's REGEXP
+     a field or a list inside [ToJson]    -> each database's JSON functions
+     is <case>                            -> the case's column = its key
    entity_type.rs    refuses a wrong entity class
+     a property that no column holds
  Sharp.Data
    DbSet             what a developer asks for
    Query             its SQL
+     the class's filters, and the SQL it starts from
    DbContext         tracks entities and saves them
+     the filters it declares, and the interceptors
    EntityEntry<T>    one tracked entity
-     one text of all its values
+     each column's value as it was read
    Database          runs transactions
+     each context of the open transaction, called before the commit and on a rollback
```

**The fault today:** the context keeps one text of all an entity's values, and walks a list to find an entity. So no code can ask what changed, each `UPDATE` writes every column, and a save of n rows takes n² steps. The context will keep each column's value, and find an entity in a `Map`.

**A column is written with its table.** Inside `EXISTS` two tables are open, so each fragment writes a column behind a marker, and `Query` puts the table's name or alias there.

**The five questions:**

1. **One Precedent?** Entity Framework Core. The deviations are listed below.
2. **Does it still hold?** Yes. Attributes still map a class, as the Architect chose.
3. **From first principles:** a value as read is stored once, and what changed follows from it.
4. **Does today's Architecture support it?** Not the text of all values, which goes.
5. **One call for each action?** Yes.

**Left out:**

- **`upsert`.** Entity Framework Core has none, and `Database.execute` runs an `INSERT … ON CONFLICT`.
- **`SavedChanges`.** It runs after each save, too early to judge the final state.
- **A case's field inside a JSON column of another property.** One property owns a column. A case can hold a struct with `[ToJson]`, and a migration moves the keys there.

## Sharp.Data, `sharp/composer/library/Sharp/Data`

### Capabilities

The Module has no `Capabilities.md`. Its whole text:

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
+ - A PHP# developer can let an app's user pick the columns a list searches and sorts by.
+ - A PHP# developer can find objects by their related objects.
+ - A PHP# developer can change or delete every row that meets a condition.
+ - A PHP# developer can put a condition on every read of a class.
+ - A PHP# developer can store a list or an object inside a row.
+ - A PHP# developer can store which case an object is in, with that case's own values.
+ - A PHP# developer can run a rule on every save, and refuse the save.
+ - A PHP# developer can check the final state of a transaction, and refuse the commit.
+ - A PHP# developer can start a checked query from SQL of their own.
+ - A PHP# developer can see what a save changes.
```

### Precedent

The Module has no `Precedent.md`. Its whole text:

```markdown
Entity Framework Core 10, for `DbContext` and everything it reaches.

Deviations:
- A column picked at run time is `property.get(entity)`, and a filter's name is a case of an enum. There both are strings.
- `[ToJson]` is an attribute, because the compiler and `sharp migrations add` read a class without running the app. There it is a call in `OnModelCreating`.
- A property that holds one of several cases is stored as a class hierarchy in one table is there.
- `transactionCommitting` takes every change of the transaction as `TransactionChanges`. There each save clears the changes, and the event data doesn't hold them.
- Code after the commit listens to an event. There it is `TransactionCommitted`.
- `fromSql` takes its values as a list, as `Database.query` does. There it takes an interpolated string.

A `Regex` in a lambda follows the database's own rules, as there.

`Cache` copies ASP.NET Core's `HybridCache`, and `Locks` Laravel's database locks.
```

### API

```diff
  DbContext(Database database)
+ DbContext(Database database, List<Interceptor> interceptors = [])
  DbSet<T> set<T>()
  async int saveChanges()
+ protected virtual void onModelCreating(ModelBuilder model)
+ List<EntityEntry<T>> entries<T>()
```

```diff
  DbSet<T>: filter, sortedBy, sortedByDescending, include, take, skip
  DbSet<T>: add, remove, toList, first, firstOrNull, count, page
+ async bool any()
+ async int executeUpdate(Function<UpdateSetters<T>(UpdateSetters<T>)> setters)
+ async int executeDelete()
+ DbSet<T> ignoreQueryFilters<TFilter>(List<TFilter> filters)
+ DbSet<T> fromSql(string sql, List<Any?> parameters = [])
```

```diff
+ UpdateSetters<T>.set<V>(Expression<Function<V(T)>> property, Expression<Function<V(T)>> value)
+ ModelBuilder.entity<T>(): EntityTypeBuilder<T>
+ EntityTypeBuilder<T>.hasQueryFilter<TFilter>(TFilter name, Expression<Function<bool(T)>> filter)
+   a TFilter that is no enum is a compile error
+ EntityEntry<T>: entity, state, property<V>(Expression<Function<V(T)>>), properties()
+ PropertyEntry<V>: property, originalValue, isModified
+ enum EntityState: Added, Unchanged, Modified, Deleted
+ [ToJson], on a property
```

```diff
+ interface Interceptor
+ interface SaveChangesInterceptor : Interceptor
+   async void savingChanges(DbContext context) uses Database, Events, Clock
+ interface DbTransactionInterceptor : Interceptor
+   async void transactionCommitting(DbContext context, TransactionChanges changes) uses Database, Events, Clock
+ TransactionChanges.entries<T>(): List<EntityEntry<T>>, each row the transaction changed, once
```

These stay:

```text
[Table] [Key] [PrimaryKey] [ForeignKey] [InverseProperty] [Index] [MaxLength] [OnDelete]
[Column], now also on a field of a struct
Database, and its SQLite, MySQL and PostgreSQL classes:
  query, queryFirst, scalar, execute, transaction, page
  PostgresDatabase: listen, wait
Page, Notification, SaveChangesError, DeleteBehavior, ReferentialAction
Migration, MigrationBuilder, Migrations, MigrateOptions, MigrationsScaffolder, Snapshot
TableBuilder, whose column<T> now takes a JsonValue as T
Cache, SystemCache, RedisCache, RedisConnection
Locks, SystemLocks, RedisLocks, LockTakenError
```

What throws:

```text
executeUpdate or executeDelete after take, skip or include   InvalidOperationException
saveChanges called by an interceptor of the same context      InvalidOperationException
sortedBy a Property that is a relation or stored as JSON      ArgumentException
fromSql after another call of the set                         InvalidOperationException
a Regex whose flags the database lacks                        ArgumentException
```

`executeUpdate` and `executeDelete` run no interceptor and change no tracked entity, as in Entity Framework Core.

**What carries the filters.** Every read of a `DbSet` does, `fromSql` included, whose SQL becomes the table the query reads. SQL given to `Database` carries none, and the comment on `hasQueryFilter` says so.

**When a transaction runs again.** The database may refuse a transaction, and `Database.transaction` then runs the body again. The context first goes back to what it held at its first call in that transaction, without what an interceptor added. So a rule that adds one adds it once.

**A query filter reads its values on each query.** An `Expression` will hold a function that computes its captured values, where it holds the values today. A query filter calls it on each query.

### Depends on

- `Sharp`: `Property`, `Tag`, `Key`. `Sharp.Text`: `Regex`.
- `Sharp.Encoding`: a value as JSON.
- `Sharp.Time`: `Instant`, `Date`, `Clock`.
- `sharp/mago` writes the SQL of each lambda when the app is built.

## sharp/mago, `sharp/mago`

### Capabilities

No line changes. The six are the library's, and the compiler checks them. Every line stays:

```diff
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
  - A PHP# developer can add an empty migration.
  - A PHP# developer can apply a project's pending migrations.
  - A PHP# developer can print a key for the key ring SHARP_KEYS.
  - A PHP# developer can see a file's syntax tree.
  - A developer can write a highlighter from what each word of a file is.
  - A PHP# developer can see a file's outline.
  - A PHP# developer can draw a machine's graph.
  - A PHP# developer can check the effects a project declares against what its tests ran.
  - A PHP# developer can inspect the configured extensions.
  - A PHP# developer can list the files sharp processes.
  - A PHP# developer can get shell completions.
```

### Precedent

`Precedent.md` stays.

### API

No command, setting or file changes. `sharp build` gives the error of prototype/shop.md.

```diff
  - The commands `sharp --help` lists.
  - sharp.toml, the project's settings.
  - .sharp/, the compiled project the runtime reads.
```

### Depends on

Nothing new. Every line of its `Module.md` stays.

## Related work

Decisions:

- [094](../../decisions/094-reflection-calls-and-sets-members.md): a member is named by a value through `get`, so a run-time column is `property.get`.
- [098](../../decisions/098-an-allow-list-is-a-type.md): an allow-list is a type, as `Property` and the enum of filters are.

Designs: [jobs-enqueue-in-a-transaction](../jobs-enqueue-in-a-transaction/design.md). A job an interceptor enqueues commits with the save.

## Overlaps

None. `emit` owns what runs after a commit, and an interceptor owns what runs before it.

## Plan

One builder builds all five in this order, and they ship in one release:

1. What the context keeps: each column's value, and a `Map` by entity.
2. Lambdas, with each column under its table's name.
3. `any`, `executeUpdate`, `executeDelete`, query filters and `fromSql`.
4. `[ToJson]` with lambdas inside it, the cases, and their migrations.
5. The interceptors, and the values put back on a second run.

## Verification

The tests of [prototype/shop.md](prototype/shop.md) hold one case for each system, and run on SQLite, MySQL and PostgreSQL: `sharp/bin/test`.

## Done when

- A project with the six forms of prototype/shop.md builds, and its tests pass on the three databases: `sharp test`.
- The build refuses an entity with a `List<string>` property, and names `[ToJson]`.
- 4,000 new rows take at most 4.5 times the instructions of 1,000.
- Loading 1,000 rows and saving a change to each takes no more instructions than on 0.24.180.
- A read with no filter and no new form runs the same SQL as on 0.24.180.

## Revisions

1. The first.
2. Adds `Regex`, `fromSql`, lambdas inside JSON and `transactionCommitting`.
3. `transactionCommitting` takes the transaction's changes.
