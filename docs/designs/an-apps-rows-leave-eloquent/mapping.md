# The build writes each class's mapping

```diff
  data.orders.filter(o => o.paid).toList()
-   EntityModel.of(Order)          reads the class by reflection, on every query
-   works out the class's part of the SQL from the model
-   for each row: finds each property by name, and sets it
-   copies each row's columns, for the save to compare
+   the parts of the SQL           constants in the program, which the query joins
+   Order's row function           one function that makes an Order from a row
+   the row itself                 kept as the copy the save compares
```

A developer writes nothing for it. For a family, the row function is one `match` over the tag, so a family of 40 classes costs a row what one class does. A computed column stands in what a read asks for, and in no write. A `[NotMapped]` property stands in neither.

## A query joins finished parts

The build already writes the SQL of each lambda, for each kind of database. It now writes the class's part too: its columns, its table and its keys. So every part is finished before the app runs, and only which parts a query has is known at the request:

```text
SELECT id, total, paid FROM orders           written by the build, from Order
  WHERE company_id = ? AND deleted_at IS NULL  written by the build, from the lambda in onModelCreating
  AND paid                                     written by the build, from filter(o => o.paid)
  ORDER BY total DESC                          written by the build, from the lambda the user's choice names
```

- **A condition on every read of a class** is one more part, with its values from this request. `ignoreQueryFilters` leaves that part out.
- **Columns that an app's user picks** come from a list of lambdas the app wrote, as today. The request picks which finished parts go in.
- **Joining** puts strings side by side. It reads no class and finds no property.

The numbers below come from a page with no such condition. The build measures one with a condition too, and `Done when` holds its limit.

## What it gives

Measured with that code written by hand, in processor time of the web app for each request:

```text
                            1 row     100 rows
today                       109 µs    1,370 µs
the build writes it          64 µs      417 µs
Rust, the same page          14 µs       52 µs
```

What is left lies in the database driver and in how `DbContext` keeps its objects. Neither knows what a class stores, so their design changes no form here.

Two forms cost a request something. `connectionOpened` adds the statement it runs, and MySQL reads a computed column back with one more.
