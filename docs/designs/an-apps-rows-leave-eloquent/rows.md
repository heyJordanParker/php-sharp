# The ten forms, as an app writes them

Each heading is the form as the moving project named it.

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
await data.entry(link).reload();
```

A trigger wrote `link.path` as the row was stored. The same object now holds it, and counts as unchanged. An object whose row is gone throws an `InvalidOperationException`, and a related object stays as it was loaded.
