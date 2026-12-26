# The eleven forms, as an app writes them

## 1. A class that is one of several, in one table

```csharp
[Table("integrations")]
[Tag("type")]
public abstract class Integration
{
    [Key]                                    // of Sharp.Data
    public late int id { get; private set; }
}

[Key("stripe")]                              // of Sharp
public class StripeIntegration : Integration { … }
```

`data.integrations.toList()` gives each row as its own class. `filter(row => row is StripeIntegration)` and a `DbSet<StripeIntegration>` read one of them.

**A family is one table.** Each class's own columns may hold null there, because another class's row has none. A row whose tag names no class throws a `FormatException` with the table and the name.

## 2. A property stored as another type

```csharp
public struct Id<T> : int { }

public Id<Domain> domainId { get; set; }
```

A struct with a backing type is one column, named as the property. It works as a key that the database fills in, as a relation's key, in a lambda, and in `executeUpdate`.

## 3. A column the database computes

```csharp
[ComputedColumnSql("amount - fee")]
public late Decimal net { get; private set; }
```

`net` holds the database's value after each save.

## 4. A settable property that is stored nowhere

```csharp
[NotMapped]
public FunnelTotals? totals { get; set; }
```

It is in no statement and no migration.

## 5. A connection kept between requests, with a value

```csharp
public class TenantRows : DbConnectionInterceptor
{
    public TenantRows(private Tenant tenant) { }

    public async void connectionOpened(Database database)
    {
        await database.scalar("SELECT set_config('app.tenant_id', ?, false)", [`${this.tenant.id}`]);
    }
}
```

```csharp
scoped PostgresDatabase(TenantRows rows) = new SystemPostgresDatabase(url, user, password, [rows]);
```

**`connectionOpened` runs before the first statement of each scope,** on its connection alone, and before any statement that waits. The pool resets a connection that comes back, so the next request finds no value of this one.

## 6. A transaction at read committed

```csharp
await this.database.transaction(() => this.count(link), isolation: IsolationLevel.ReadCommitted);
```

**Isolation follows .NET's `TransactionScope`.** A `transaction` inside another runs in the open one. One that names another isolation than the open one throws an `InvalidOperationException`, because its body would lose what it asked for. With none named, the outermost is serializable, as today.

## 7. One snapshot around a whole read

```csharp
return await this.database.readTransaction(() => action.run(request));
```

**A read transaction runs its body once,** since it can't conflict and has nothing to take back. So the body may call anything. The database refuses a write in it, and `saveChanges` or `transaction` inside it throws first.

**Inside another transaction it keeps its promise or throws:**

- In a `readTransaction`, it runs in the open snapshot.
- In a serializable `transaction`, it runs in the open one, whose reads already come from one moment, and sees what that one wrote.
- In a `transaction` at `ReadCommitted`, it throws, because each read there comes from a moment of its own.

## 8. A rule after a save, which may save again

```csharp
public async void savedChanges(DbContext context, TransactionChanges changes)
{
    for (const entry of changes.entries<Order>()) {
        entry.entity.contact.revenue = await this.paidBy(entry.entity.contact);
    }
    await context.saveChanges();
}
```

**`savedChanges` runs after a save that wrote or held a marked row, and not after an empty one.** That ends a chain of rules that each save again. `transactionCommitting` still runs once, before the commit, with every change of the chain.

## 9. A row marked as changed

```csharp
data.entry(contact).state = EntityState.Modified;
```

Its rules run though no column differs.

**A marked row writes only what differs.** Another call may have changed the other columns since the row was read, and writing all of them would undo that.

## 10. A saved row, read again

```csharp
const locked = await data.orders.fromSql("SELECT * FROM orders WHERE id = ? FOR UPDATE", [order.id]).first();
```

`locked` is the object `order`, and it holds what the row holds now. So an app that asks `order.invoiceNumber == null` after the lock gets the true answer. The same query without the lock gives a link the `path` that a trigger wrote.

**Each query brings the newest values into the objects the context already tracks,** those of an `include` too. For each column:

- One the app hasn't changed takes the row's value, and counts as unchanged.
- One the app changed keeps the app's value, while the row still holds the old one.
- One the app changed, and another call too, throws an `InvalidOperationException`: "`Order.status` changed in the database after this object was read, and the object changes it too. Read the row before you change it."

Two values that PHP# calls equal, such as the `Decimal`s 1.5 and 1.50, are no change. An object that is marked as deleted stays as it is. When `transaction` runs its body again, the objects first go back to what they held before it, as today.

**There is no `reload`,** since each query does its work. A lock can't be taken without the new values, so no app can forget the second step.

## 11. A sum the build checks

```csharp
const paid = await data.orders
    .filter(order => order.contactId == contact.id && order.status == OrderStatus.Paid)
    .sum(order => order.total.cents);
```

`sum`, `min` and `max` take a lambda that names one column, and run over the rows that `toList` would give, query filters included. An empty set has the sum 0, and `null` as its `min` and `max`. A column that is null in a row leaves that row out. An `int` column's sum is an `int` on each database. A `Decimal` on SQLite throws, as in a filter, because SQLite stores it as text.

## How each is tested

Each on SQLite, MySQL and PostgreSQL where the database has it, as a `[Test]` of the library:

- **A family:** three classes in one table are stored, read as the base and as one of them, changed and removed. A row with an unknown tag throws.
- **Columns:** an `Id<T>` as key, relation and filter. A computed value after an insert and an update. A `[NotMapped]` list builds and is in no statement.
- **The connection:** `connectionOpened` runs once in each scope, before its first statement, and its value is gone in the next scope.
- **Isolation:** two calls read one row, then lock it at `ReadCommitted` and raise its counter. Both count. The same two number one invoice, and it keeps the first number. A `transaction` that asks for `Serializable` inside it throws.
- **A read transaction:** a row that another call deletes between two reads is in both, also when each read is a `readTransaction` of its own inside it.
- **Rules:** a rule that saves in `savedChanges` starts the second rule, and a refused transaction leaves nothing of either.
- **A marked row:** the rules run, and a column another call changed keeps its new value.
- **A row read again:** the same object holds what a trigger wrote, and is unchanged. A column the app changed keeps its value, and throws when another call changed it too.
- **A sum:** of `int`, `float` and `Decimal`, of no rows, and after `take`.
