# What `Sharp.Data` leaves out of Entity Framework Core 10

This becomes the section `## Left out` of `Precedent.md`. It was made by going through [each page of its documentation](https://learn.microsoft.com/en-us/ef/core/), in the order of its contents. A page that isn't named here has a form in PHP#, or tells of one database that PHP# has no driver for.

## A class and its columns

- A table for each class of a family (TPT and TPC).
- An owned type, two classes in one table, and one class in two tables. A struct in a class stores its fields in columns of the same row.
- A class with no key, a view, and a query as a class. `Database.query` reads those rows.
- A relation of many to many. The table between is a class with two relations.
- A relation that points at another column than the primary key. A `filter` on that column reads those rows.
- A shadow property. Each column has a property, which may be `private`.
- A field as a column.
- A sequence, a value generator, and a column's default from the database. The property's initial value is its default.
- `[ConcurrencyCheck]` and `[Timestamp]`. A transaction and `FOR UPDATE` guard a row.
- A value comparer. PHP# compares what each column stores.
- Spatial types.
- Data that a migration keeps in step with the model. A migration runs SQL.
- A model that changes while the app runs, and a rule for many classes at once.
- An index with a filter or an order of its own, a check constraint, and a comment. A migration writes each as SQL.

## A query

- `Select` into another shape, `GroupBy`, `Join`, `SelectMany`, `Distinct`, `Union`, `Sum`, `Min`, `Max` and `Average`. `Database.query` and `Database.scalar` run that SQL.
- `Single` and `Last`. `first` with a filter or the opposite order reads that row.
- `Find`, which reads no row that is tracked. `filter` on the key reads one, and `entry(…).reload()` brings its newest values.
- `AsNoTracking`. Each entity a query gives is tracked.
- `ThenInclude`, a filter in an `Include`, two lists in one query, and a split query. Each list has its own query.
- A relation that loads when it is read. Reading one that no query loaded throws.
- `EF.Functions`, and a function of the database in a lambda. `fromSql` holds it.
- A tag on a query's SQL, a compiled query, and a stream of rows.

## A save

- `Attach`, `Update`, and `ChangeTracker.Clear`. A row is read before it is changed.
- A savepoint. A `transaction` in another runs in the open one.
- An `ExecutionStrategy` of the app's own. `transaction` runs again after a conflict.
- An event for each state change, and the interceptors for a command, a query's rows and a model.

## Around it

- `EnsureCreated`, classes written from a database, a migration as a program or as an SQL script.
- A provider of the app's own, and an in-memory one. A test opens SQLite in memory.
- Two contexts that share a pool, or one model compiled ahead. PHP# compiles each query with the app.
