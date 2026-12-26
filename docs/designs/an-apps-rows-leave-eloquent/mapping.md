# The build writes each class's mapping

```diff
  data.orders.filter(o => o.paid).toList()
-   EntityModel.of(Order)          reads the class by reflection, on every query
-   writes the SQL from the model
-   for each row: finds each property by name, and sets it
-   copies each row's columns, for the save to compare
+   the query's SQL                a constant in the program
+   Order's row function           one function that makes an Order from a row
+   the row itself                 kept as the copy the save compares
```

A developer writes nothing for it. For a family, the row function is one `match` over the tag, so a family of 40 classes costs a row what one class does. A computed column stands in what a read asks for, and in no write. A `[NotMapped]` property stands in neither.

Measured with that code written by hand, in processor time of the web app for each request:

```text
                            1 row     100 rows
today                       109 µs    1,370 µs
the build writes it          64 µs      417 µs
Rust, the same page          14 µs       52 µs
```

What is left lies in the database driver and in how `DbContext` keeps its objects. Neither knows what a class stores, so their design changes no form here.

Two forms cost a request something. `connectionOpened` adds the statement it runs, and MySQL reads a computed column back with one more.
