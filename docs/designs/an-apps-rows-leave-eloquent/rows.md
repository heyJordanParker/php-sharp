# The nine forms, now and after

Each is a part of Entity Framework Core 10 as it stands today, with the page of its documentation. "Now" is what PHP# 0.24.216 makes a developer write.

## 1. Several classes in one table

One table holds a row for each platform an app connects to. A Stripe row and a Mailgun row have different columns.

```csharp title="now: one class with every platform's columns, each nullable"
[Table("integrations")]
public class Integration
{
    [Key]
    public late int id { get; private set; }
    public string type { get; set; }
    public string? stripeAccount { get; set; }
    public string? mailgunDomain { get; set; }
}
```

```csharp title="after: one class for each platform"
[Table("integrations")]
[Tag("type")]
public abstract class Integration
{
    [Key]                                    // of Sharp.Data
    public late int id { get; private set; }
}

[Key("stripe")]                              // of Sharp
public class StripeIntegration : Integration
{
    public string account { get; set; }
}
```

`data.integrations.toList()` gives each row as its own class. `filter(row => row is StripeIntegration)` and a `DbSet<StripeIntegration>` read one of them.

**A family is one table.** Each class's own columns may hold null there, because another class's row has none. A row whose tag names no class throws a `FormatException` with the table and the name.

`sharp migrations add` writes the family's one table, with the tag's column and every class's columns.

[Inheritance](https://learn.microsoft.com/en-us/ef/core/modeling/inheritance), table per hierarchy, its default.

## 2. A value type in one column

```diff lang="csharp"
- public int domainId { get; set; }            // any int fits, an order's id too
+ public struct Id<T> : int { }
+ public Id<Domain> domainId { get; set; }     // the column `domainId`
```

Now, `Id<Domain>` is stored in a column `domainId_value`. A struct with a backing type becomes one column, named as the property. It works as a key that the database fills in, as a relation's key, in a lambda, and in `executeUpdate`.

[Value conversions](https://learn.microsoft.com/en-us/ef/core/modeling/value-conversions).

## 3. A column the database computes

```diff lang="csharp"
- public Decimal net => this.amount - this.fee;    // the formula a second time, beside the table's
+ [ComputedColumnSql("amount - fee")]
+ public late Decimal net { get; private set; }    // the database's value, after each save
```

Now, a settable `net` is written by each insert, and PostgreSQL refuses to write a generated column.

A value the app gives `net` is never written, and `sharp migrations add` writes the column with its SQL, stored.

[Computed columns](https://learn.microsoft.com/en-us/ef/core/modeling/generated-properties#computed-columns).

## 4. A property in no table

```diff lang="csharp"
+ [NotMapped]
  public FunnelTotals? totals { get; set; } = null;
```

Now, each settable property is a column. It is then in no statement and no migration.

[Included and excluded properties](https://learn.microsoft.com/en-us/ef/core/modeling/entity-properties#included-and-excluded-properties).

## 5. A transaction with an isolation

```diff lang="csharp"
- await this.database.transaction(() => this.count(link));
+ await this.database.transaction(() => this.count(link), isolation: IsolationLevel.ReadCommitted);
```

Now, every transaction is serializable. Of 200 visits that raise one counter, 50 at a time, 25 are stored and 175 throw. At `ReadCommitted`, each waits for its turn on the row.

- `Serializable`, the default: as if one transaction ran after another. One that conflicts runs again, up to five times.
- `ReadCommitted`: each statement sees what is committed when it starts.

**A `transaction` inside another runs in the open one.** One that names another isolation than the open one throws an `InvalidOperationException`, because its body would lose what it asked for. .NET's `TransactionScope` does the same.

On SQLite each level runs as serializable, because one writer at a time is all it has.

**A whole read from one moment** is a call of its own:

```diff lang="csharp"
- return await action.run(input);
+ return await this.database.readTransaction(() => action.run(input));
```

Now, a page that reads an order and then its lines can get the lines of a later moment. Inside, each statement sees what was committed when it began. PostgreSQL and MySQL call it `REPEATABLE READ, READ ONLY`.

**Its body may call anything,** where the body of `transaction` is held to the database, events and the clock. `transaction` runs its body again after a conflict, and a mail sent there would go out twice. A read never conflicts, so its body runs once. That lets an app pick what to run by a name, as `action` here. A write inside it, or a `transaction`, throws an `InvalidOperationException`.

Inside an open `transaction` that is serializable it runs in that one, which sees one moment already. Inside one at `ReadCommitted` it throws. A `readTransaction` inside another goes on in the same moment, so a read can call a list that opens its own.

[Transactions](https://learn.microsoft.com/en-us/ef/core/saving/transactions), `BeginTransaction(IsolationLevel)`.

## 6. A saved row, read again

```diff lang="csharp"
  await this.database.execute("SELECT 1 FROM orders WHERE id = ? FOR UPDATE", [order.id]);
+ await data.entry(order).reload();
  if (order.invoiceNumber == null) { … }
```

Now, a second query for the row gives the same object with its old values, so a request can't see what another one stored before it got the lock. `reload` reads the row by its key and sets each column's property, and the object counts as unchanged. An object that was only added stays as it is. A row that is gone throws an `InvalidOperationException` with the class and the key.

[Accessing tracked entities](https://learn.microsoft.com/en-us/ef/core/change-tracking/entity-entries), `ReloadAsync`.

## 7. Rules that run though no column changed

```diff lang="csharp"
+ data.entry(contact).setState(EntityState.Modified);
  await data.saveChanges();                        // the contact's rules run
```

Now, `state` can only be read. A developer who changes a contact's custom field, which is a row of another table, can't start the contact's own rules.

**A marked row writes only what differs.** Another call may have changed the other columns since the row was read, and writing all of them would undo that.

[Accessing tracked entities](https://learn.microsoft.com/en-us/ef/core/change-tracking/entity-entries), `EntityEntry.State`.

## 8. A rule after a save

```diff lang="csharp"
  public class Totals : SaveChangesInterceptor
  {
      public async void savingChanges(DbContext context) { … }                             // before the rows are written
+     public override async void savedChanges(DbContext context, TransactionChanges changes)  // after, in the same transaction
+     {
+         for (const entry of changes.entries<Order>()) {
+             entry.entity.contact.revenue = await this.paidBy(entry.entity.contact);
+         }
+         await context.saveChanges();
+     }
  }
```

Now, a rule that needs the stored rows, such as a sum over them, has no place. `savedChanges` may save again.

**It runs after a save that wrote or held a marked row, and not after an empty one.** That ends a chain of rules that each save again. `transactionCommitting` still runs once, before the commit, with every change of the chain.

[Interceptors](https://learn.microsoft.com/en-us/ef/core/logging-events-diagnostics/interceptors), `SavedChanges`.

## 9. A value on each request's connection

```diff lang="csharp"
+ public class TenantRows : DbConnectionInterceptor
+ {
+     public TenantRows(private Tenant tenant) { }
+     public async void connectionOpened(Database database)
+     {
+         await database.scalar("SELECT set_config('app.tenant_id', ?, false)", [`${this.tenant.id}`]);
+     }
+ }

- scoped PostgresDatabase() = new SystemPostgresDatabase(url, user, password);
+ scoped PostgresDatabase(TenantRows rows) = new SystemPostgresDatabase(url, user, password, [rows]);
```

Now, each request handler has to make that call itself before its first query. PostgreSQL's row-level security reads the value, so a handler that forgets it shows no rows, or another tenant's.

**`connectionOpened` runs before the first statement of each scope,** on its connection alone, and before any statement that waits. The pool resets a connection that comes back, so the next request finds no value of this one.

[Interceptors](https://learn.microsoft.com/en-us/ef/core/logging-events-diagnostics/interceptors), `DbConnectionInterceptor`.

## What throws

```text
a transaction that names another isolation than the open one     InvalidOperationException
a transaction or a write in a readTransaction                    InvalidOperationException
reload of a row that is gone                                     InvalidOperationException
saveChanges by savingChanges or transactionCommitting            InvalidOperationException, as today
a row whose tag names no class of the family                     FormatException
```

## What is left out

`Precedent.md` names each part of Entity Framework Core 10 that `Sharp.Data` has not, with what a developer writes in its place: [left-out.md](left-out.md).

## How each is tested

Each on SQLite, MySQL and PostgreSQL where the database has it, as a `[Test]` of the library:

- **A family:** three classes in one table are stored, read as the base and as one of them, changed and removed. A row with an unknown tag throws.
- **Columns:** an `Id<T>` as key, relation and filter. A computed value after an insert and an update. A `[NotMapped]` list builds and is in no statement.
- **The connection:** `connectionOpened` runs once in each scope, before its first statement, and its value is gone in the next scope.
- **Isolation:** two calls read one row, then lock it at `ReadCommitted`, reload it and raise its counter. Both count. The same two number one invoice, and it keeps the first number. A `transaction` that asks for `Serializable` inside it throws.
- **A read from one moment:** a row that another call deletes between two reads is in both. Its body calls an interface whose class is picked by name and has any effect. A write in it throws. One inside another reads the same moment.
- **Rules:** a rule that saves in `savedChanges` starts the second rule, and a refused transaction leaves nothing of either.
- **A marked row:** the rules run, and a column another call changed keeps its new value.
- **A reload:** the same object holds what a trigger wrote, and is unchanged. A row that is gone throws.
