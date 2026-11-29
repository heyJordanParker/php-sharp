# 46. `==` on nullable types

## Decision

`==` and `!=` on a nullable type are lifted. Null equals only null, and two non-null values use the type's own `==`, including a declared `operator ==`. A class's `operator ==` takes two non-null values, so it never sees a null. `x != null` is the normal null check and never runs user code. `x is null` and `x is not null` stay valid as ordinary patterns.

## Options

### Chosen: lifted `==` and `!=`

<!-- example decision-046-chosen: statements
public class Money
{
    public static Money zero { get; } = new Money(0);
    public Money(public int amount { get; }) { }
    public static bool operator ==(Money a, Money b) => a.amount == b.amount;
    public int hash() => this.amount;
}
Money total = new Money(0);
-->
```csharp
Money? price = null;
price == null;                   // compiles; runs: true, without running Money's ==
price == Money.zero;             // compiles; runs: false, without running Money's ==
total == Money.zero;             // compiles; runs: Money's ==, because total is a Money
if (price != null) { … }         // compiles: the normal null check
if (price is not null) { … }     // compiles: an ordinary pattern
```

The null check every PHP programmer writes works as it reads, and an `operator ==` is written for two real values.

### Rejected: `is null` and `is not null` as the only null check

<!-- example decision-046-rejected: ignore a rejected option -->
```csharp
if (price != null) { … }         // compile error: write price is not null
if (price is not null) { … }     // compiles
```

Every null check needs a pattern, and the familiar `!= null` becomes an error. The pattern form exists to keep a user-defined `==` away from null, and lifting already does that.

## Spec

- [Section 19, Equality, comparison and operators](../spec.md#19-equality-comparison-and-operators)
- [Section 21, Pattern matching](../spec.md#21-pattern-matching)
