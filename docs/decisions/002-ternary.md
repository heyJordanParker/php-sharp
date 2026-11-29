# 2. The ternary

## Decision

The ternary is `c ? a : b` only. PHP's two-operand `a ?: b` is gone, because `??` covers null.

## Options

### Chosen: `c ? a : b` and `??`

<!-- example decision-002-chosen: statements alone
public class Member { public string? nickname { get; set; } = null; public string email { get; set; } = "ada@example.com"; }
Order order = new Order();
Member user = new Member();
-->
```csharp
const label = order.paid ? "Paid" : "Open";   // compiles: order.paid is a bool
const name = user.nickname ?? user.email;     // compiles; runs: email only when nickname is null, so "" stays ""
const name = user.nickname ?: user.email;     // parse error
```

### Rejected: keep PHP's `a ?: b`

<!-- example decision-002-rejected: ignore a rejected option -->
```csharp
const name = user.nickname ?: user.email;     // compiles; runs: email when nickname is null, "" or "0"
const shown = user.isAdmin ?: user.isOwner;   // compiles; runs: the same as user.isAdmin || user.isOwner
```

`?:` tests truthiness, so it replaces `""` and `"0"` along with null. Conditions are `bool` in PHP# ([decision 3](003-bool-conditions.md)), so on a `bool` it only repeats `||`.

## Precedent

- **Rejected:** PHP.

## Spec

[Section 21, Pattern matching](../spec.md#21-pattern-matching)
