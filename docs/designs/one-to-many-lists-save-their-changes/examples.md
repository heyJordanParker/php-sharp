# Cross-Language Comparison: PHP# (Drizzle), TypeScript (Drizzle), C# (EF Core 10), and Rust (SQLx)

## 1. Add a volume, delete an old volume, and add a M:N link in one transaction

### PHP# (Drizzle precedent)
```sharp
await db.transaction(async () => {
    const added = await db.insert(new Volume("Dune", shelf.id)).returningOne();
    await db.delete<Volume>().filter(v => v.id == oldId).execute();
    await db.insert(new PostLabel(post.id, label.id)).execute();
});

const loaded = await db.from<Shelf>().include(s => s.volumes).first();
// loaded.volumes is `late List<Volume> { get; }`: calling `loaded.volumes.add(...)` fails at compile time.
```

### TypeScript (Drizzle)
```ts
await db.transaction(async (tx) => {
  const [added] = await tx.insert(volumes).values({ title: "Dune", shelfId: shelf.id }).returning();
  await tx.delete(volumes).where(eq(volumes.id, oldId));
  await tx.insert(postLabels).values({ postId: post.id, labelId: label.id });
});

const loaded = await db.query.shelves.findFirst({ with: { volumes: true } });
```

### C# (EF Core 10, stateful tracker contrast)
```csharp
shelf.Volumes.Add(new Volume("Dune"));
shelf.Volumes.Remove(oldVolume);
post.Labels.Add(label);
await db.SaveChangesAsync(); // implicit INSERT + orphan DELETE + join INSERT
```

### Rust (SQLx)
```rust
let mut tx = pool.begin().await?;
let added = sqlx::query_as!(
    Volume,
    "INSERT INTO volumes (title, shelf_id) VALUES ($1, $2) RETURNING *",
    "Dune", shelf.id
).fetch_one(&mut *tx).await?;
sqlx::query!("DELETE FROM volumes WHERE id = $1", old_id).execute(&mut *tx).await?;
sqlx::query!("INSERT INTO post_labels (post_id, label_id) VALUES ($1, $2)", post.id, label.id)
    .execute(&mut *tx).await?;
tx.commit().await?;
```

---

## 2. Audit rule ("title went from A to B") and transaction final-state check

### PHP# (Drizzle precedent with `RowChange<T>` and `TransactionChanges`)
```sharp
public class AuditTitleChange : DbStatementInterceptor
{
    public async void after(DbStatement statement, int affected)
    {
        for (const change of statement.changesOf<Volume>()) {
            if (change.before is Volume old && change.after is Volume next && old.title != next.title) {
                await this.log.write(`title went from ${old.title} to ${next.title}`);
            }
        }
    }
}

public class RequireNonEmptyShelf : DbTransactionInterceptor
{
    public async void committing(Database db, TransactionChanges changes)
    {
        for (const change of changes.entries<Volume>()) {
            if (change.before is Volume removed && change.after is null) {
                // verify shelf still has another volume or throw to roll back
            }
        }
    }
}
```

### TypeScript (Drizzle — manual before-read inside transaction)
```ts
await db.transaction(async (tx) => {
  const [before] = await tx.select().from(volumes).where(eq(volumes.id, id)).for("update");
  const [after] = await tx.update(volumes).set({ title: nextTitle }).where(eq(volumes.id, id)).returning();
  if (before.title !== after.title) {
    await log(`title went from ${before.title} to ${after.title}`);
  }
});
```

### C# (EF Core 10 `SaveChangesInterceptor`)
```csharp
foreach (var entry in context.ChangeTracker.Entries<Volume>()) {
    var title = entry.Property(v => v.Title);
    if (title.IsModified) {
        await log.WriteAsync($"title went from {title.OriginalValue} to {title.CurrentValue}");
    }
}
```

### Rust (SQLx on PostgreSQL 17 with `SELECT ... FOR UPDATE` + `RETURNING`)
```rust
let before = sqlx::query!("SELECT title FROM volumes WHERE id = $1 FOR UPDATE", id)
    .fetch_one(&mut *tx).await?;
let after = sqlx::query!("UPDATE volumes SET title = $1 WHERE id = $2 RETURNING title", next_title, id)
    .fetch_one(&mut *tx).await?;
if before.title != after.title {
    log(format!("title went from {} to {}", before.title, after.title)).await?;
}
```
