# 7. Type arguments at runtime

## Decision

Generic classes and methods keep their written type arguments at runtime. A collection's elements are checked once, where the collection crosses in from plain PHP, and `as` to a collection type checks every element and gives null on a wrong one. Decision 29 carries inferred type arguments at runtime too.

## Options

### Chosen: written type arguments at runtime, elements checked at the border

<!-- example decision-007-chosen: statements
public class PaginatedList<TItem> { public PaginatedList(List<TItem> rows) { } }
List<Order> rows = [];
LegacyCart legacy = new LegacyCart();
Line shipping = new Line();
Any? payload = ["paid"];
-->
```csharp
const page = new PaginatedList<Order>(rows);
if (page is PaginatedList<Order>) { … }       // compiles; runs: true, read from the type argument new wrote

List<Line> lines = legacy.lines();            // plain PHP returned it: every element is checked here, once
lines = Cart.withShipping(lines, shipping);   // PHP# to PHP#: nothing is checked, because the checker proved it

const tags = payload as List<string> ?? throw new BadPayload(payload);   // checks every element, and throws on a wrong one
```

### Rejected: every collection tagged, every write checked

<!-- example decision-007-rejected-1: ignore a rejected option -->
```csharp
List<Line> lines = [];
for (const item of cart.items) {
    lines.add(item.line);                     // compiles; runs: checks that item.line is a Line, on every pass
}
```

Every collection carries its element type, and every write checks the element, including the writes the checker already proved.

### Rejected: type arguments erased

<!-- example decision-007-rejected-2: ignore a rejected option -->
```csharp
if (page is PaginatedList<Order>) { … }       // compile error: type arguments do not exist at runtime
List<Line> lines = legacy.lines();            // compiles; runs: nothing is checked, so a wrong element fails later, where it is used
```

### Rejected: erased, with an opt-in `reify`

<!-- example decision-007-rejected-3: ignore a rejected option -->
```csharp
public class PaginatedList<reify TItem> { … }   // not PHP#: a class opts in with a marker
if (page is PaginatedList<Order>) { … }          // compiles only when PaginatedList wrote the marker
```

Each class author decides whether its type arguments exist at runtime, and every caller must know which choice the author made.

## Spec

- [Section 11, Generics](../spec.md#11-generics)
- [Section 12, Collections](../spec.md#12-collections)
- [Section 21, Pattern matching](../spec.md#21-pattern-matching)
