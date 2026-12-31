# Cross-Language Comparison: PHP# (Drizzle), TypeScript (Drizzle), C# (EF Core 10), and Rust (SQLx)

Same program in all four languages: add a new `Volume` to a `Shelf` and delete an old `Volume` inside one transaction, then add a many-to-many `PostLabel` link.

## PHP# (Drizzle precedent)
```sharp
await db.transaction(async () => {
    const added = await db.insert(new Volume("Dune", shelf.id)).returningOne();
    await db.delete<Volume>().filter(v => v.id == oldId).execute();
    await db.insert(new PostLabel(post.id, label.id)).execute();
});

const loaded = await db.from<Shelf>().include(s => s.volumes).first();
```

## TypeScript (Drizzle)
```ts
await db.transaction(async (tx) => {
  const [added] = await tx.insert(volumes).values({ title: "Dune", shelfId: shelf.id }).returning();
  await tx.delete(volumes).where(eq(volumes.id, oldId));
  await tx.insert(postLabels).values({ postId: post.id, labelId: label.id });
});

const loaded = await db.query.shelves.findFirst({ with: { volumes: true } });
```

## C# (EF Core 10, stateful change tracker contrast)
```csharp
shelf.Volumes.Add(new Volume("Dune"));
shelf.Volumes.Remove(oldVolume);
post.Labels.Add(label);
await db.SaveChangesAsync(); // implicit INSERT + orphan DELETE + join INSERT
```

## Rust (SQLx)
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
