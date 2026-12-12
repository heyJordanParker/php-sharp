# 20. Variables created by `is not`

## Decision

A variable created by `is not` stays in scope after an `if` whose block always exits. A block always exits when every path through it ends in `return`, `throw`, `break` or `continue`. No new syntax.

## Options

### Chosen: the variable outlives an `if` that always exits

<!-- example decision-020-chosen: members
private Map<string, int> prices = ["pro": 2900];
private Receipt charge(int orderId, int price) => new Receipt();
-->
```csharp
public Receipt checkout(Map<string, int|string> payload, string field, string plan)
{
    if (payload[field] is not int orderId) { throw new BadPayload(field); }
    if (this.prices[plan] is not int price) { return Receipt.unknownPlan(plan); }
    return this.charge(orderId, price);                     // orderId and price are both known here
}
```

Each check leaves early, and the code after it reads the variable at the top level of the method.

### Rejected: the variable ends with its `if`

<!-- example decision-020-rejected: ignore a rejected option -->
```csharp
public Receipt checkout(Map<string, Any?> payload, string plan)
{
    if (payload["orderId"] is int orderId) {
        if (this.prices[plan] is int price) {
            return this.charge(orderId, price);
        }
        return Receipt.unknownPlan(plan);
    }
    throw new BadPayload("orderId");
}
```

Each check nests the rest of the method one level deeper, and each failure is handled far from its check.

## Spec

- [Section 3, Scope](../spec.md#3-scope)
- [Section 21, Pattern matching](../spec.md#21-pattern-matching)
