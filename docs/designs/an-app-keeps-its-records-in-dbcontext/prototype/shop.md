# A shop that keeps its records in `DbContext`

What a developer writes for each of the six, in a shop with Tenants.

**A list that picks its columns.** One method searches the rows of any class. The columns come from the request, as `Property` values:

```csharp
public DbSet<T> search<T : Object>(DbSet<T> rows, List<Property> columns, Regex pattern, Property sort) =>
    rows
        .filter(row => columns.any(column => pattern.matches(column.get(row) as string ?? "")))
        .sortedBy(row => sort.get(row));
```

`contains(text, ignoreCase: true)` stands where a plain search is enough. A relation is a `Property` too, so the list also searches a related row, or a table that holds an account's own fields:

```csharp
rows.filter(row => relation.get(row) is Object related && pattern.matches(column.get(related) as string ?? ""))
rows.filter(row => (relation.get(row) as List<Object>)
    ?.any(value => pattern.matches(column.get(value) as string ?? "")) ?? false)
```

`typeof(Order).property("title")` gives such a value, and null for a name the class doesn't have. So no text from a request reaches the SQL.

**Orders that hold a paid line,** and a column of a related row:

```csharp
data.orders.filter(order => order.lines.any(line => line.paid) && order.customer.email.endsWith(domain))
await data.orders.filter(order => order.id == id).any()
```

**The last lamp.** The call gives how many rows changed, and 0 when none was left:

```csharp
const sold = await data.products
    .filter(product => product.id == id && product.stock > 0)
    .executeUpdate(row => row.set(product => product.stock, product => product.stock - 1));
await data.sessions.filter(session => session.endsAt < now).executeDelete();
```

**One Tenant's rows.** The context declares the filter, and every read, count, relation, `executeUpdate` and `executeDelete` of the class carries it:

```csharp
protected override void onModelCreating(ModelBuilder model)
{
    model.entity<Order>().hasQueryFilter(ShopFilter.Tenant, order => order.tenantId == this.tenant.id);
}
```

The value is read again for each query, so a job that goes from one Tenant to the next never reads the wrong one. A read leaves the filter out by its name: `data.orders.ignoreQueryFilters([ShopFilter.Tenant])`. `ShopFilter` is an enum of the app.

SQL that no lambda can say starts from the set, so it carries the filter too:

```csharp
data.orders.fromSql("SELECT * FROM orders WHERE extra @> ?::jsonb", [wanted]).sortedBy(order => order.id)
```

SQL given to `Database.query` carries no filter.

**A status with its own fields.** `Subscription` is a sealed interface with `[Tag("status")]`, and its cases are structs with `[Key("active")]` and `[Key("paused")]`:

```csharp
public Subscription status { get; }            // columns status, status_plan, status_until
[ToJson]
public List<string> labels { get; }            // one JSON column, labels

data.accounts.filter(account => account.status is Paused paused && paused.until < now)
data.orders.filter(order => order.labels.contains("gift") && order.details.viewers > 3)
data.orders.executeUpdate(row => row.set(order => order.details.viewers, order => order.details.viewers + 1))
```

The last two read and change inside a JSON column.

The column `status` holds the key of the case. A field the row's case doesn't have is null. `[Column("paused_until")]` on a field names its column.

**A rule on save.** The app writes a class, and gives it to its context:

```csharp
public class KeepUsedParts : SaveChangesInterceptor
{
    public async void savingChanges(DbContext context) uses Database, Events, Clock
    {
        for (const entry of context.entries<Part>()) { … }
    }
}
public ShopData(Database database, KeepUsedParts parts, CheckOrders check) : super(database, [parts, check]) {}
```

**A rule on the final state.** A transaction may save several times, and this runs once after the last save:

```csharp
public class CheckOrders : DbTransactionInterceptor
{
    public async void transactionCommitting(DbContext context, TransactionChanges changes) uses Database, Events, Clock
    {
        const changed = changes.entries<Order>();   // every order the transaction changed, once each
        …                                           // throw to refuse the commit
        emit new OrdersChanged(changed.map(entry => entry.entity.id));
    }
}
```

What the rule can use:

```text
savingChanges            before the rows are written, in the transaction
                         changes entities, adds rows, or refuses the save with a throw
transactionCommitting    once, after every save, right before the commit
                         each new row has its key, and a throw rolls everything back
entry.state              Added, Modified or Deleted
entry.property(part => part.name)     isModified, originalValue
                         in transactionCommitting, the value before the transaction
entry.properties()       the same for every column
```

A row that was added and deleted in the same transaction is no change. An interceptor can't call `saveChanges` of its own context.

**After the commit:** the event above reaches its listeners once, with every changed order, also when the transaction ran twice.

The error names what to write instead:

```text
`Order.labels` is a `List<string>`, which no column holds. Store it as JSON: [ToJson].
```

## The tests

Each is a test that runs on SQLite, MySQL and PostgreSQL, and expects the same rows on each:

```text
Lambdas      each form of UX, beside the same condition in memory
             200 rows, a null in every nullable column: the same rows
Search       one generic method, over two classes, with a Regex
             the rows whose own, related or listed column matches
Counter      20 processes run executeUpdate on a stock of 10
             10 get 1, 10 get 0, and the stock is 0
Filter       the Tenant changes between two queries
             each reads its own rows, also by include, any, fromSql and executeDelete
Cases        a row goes from one case to another
             the first case's columns are null
Refusal      an interceptor throws, before and after the rows are written
             the database is as it was
Final state  a transaction saves twice, and only the second save meets the rule
             it commits, the rule ran once, and saw both saves' rows
Second run   the database refuses the transaction once, under a rule that adds one
             the row holds one more, and the event reaches its listener once
Migration    sharp migrations add, twice
             the JSON and case columns, then no change
```
