# What changes in the language

No keyword, no syntax and no type rule changes. The compiler accepts two things it refuses or reports today:

- A class under a `[Table]` class with `[Tag]` counts as used, because a query makes it. Today the build says "Nothing uses `StripeIntegration`, so it never runs."
- `T` in `struct Id<T> : int` tells one id from another. Today the build says "Type parameter `T` is never used in class `Id`."

And it refuses five things, each an entity that no table can hold:

```text
`Mailgun` is a class of the table `integrations` and has no key. Name it: [Key("mailgun")].
`Mailgun` names a table of its own, and `Integration` already names `integrations`. Remove one.
`Stripe` and `Mailgun` both have the key `stripe`. Each class of a table has its own.
`Stripe.limit` is an `int` and `Mailgun.limit` a `string`, in one column. Name another: [Column("…")].
`Funnel.totals` is in no table, because it is [NotMapped], so a query can't read it.
```

`[NotMapped]` and `[ComputedColumnSql]` on a field are refused as `[Key]` on one is.
