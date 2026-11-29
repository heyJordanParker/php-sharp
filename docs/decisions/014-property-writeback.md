# 14. Changing a value held in a property

## Decision

Changing a collection held in a property writes it back through the property's `set`. A struct never changes (decision 64), so `this.origin.x = 5` is a compile error.

## Options

### Chosen: write back through `set`

<!-- example decision-014-chosen: statements alone 8
Order order = new Order();
Line line = new Line();
-->
```csharp
public class Order
{
    public List<Line> lines { get; private set; } = [];

    public void add(Line line) { this.lines.add(line); }   // compiles; runs: reads lines, changes the copy, writes it back through the private set
}

order.lines.add(line);    // compile error outside Order: lines has a private set
let copy = order.lines;
copy.add(line);           // compiles; runs: changes only copy
```
<!-- run decision-014-chosen
copy.count();          // 1
order.lines.count();   // 0
-->

The `set` still decides who may change the property, so `{ get; private set; }` keeps outside code from changing the collection.

### Rejected: a compile error

<!-- example decision-014-rejected-1: ignore a rejected option -->
```csharp
this.lines.add(line);     // compile error: lines returns a copy

let lines = this.lines;
lines.add(line);
this.lines = lines;       // compiles: three lines for one change
```

### Rejected: a runtime error (PHP's hooked properties)

<!-- example decision-014-rejected-2: ignore a rejected option -->
```csharp
public void add(Line line) { this.lines.add(line); }   // compiles; runs: throws Error "Indirect modification of Order::$lines is not allowed"
```

The checker accepts a change that always fails when it runs.

## Precedent

- **Rejected, a runtime error:** PHP 8.5's hooked properties. `$order->lines[] = $line` on a hooked array property throws `Error: Indirect modification of Order::$lines is not allowed`.

## Spec

- [Section 12, Collections](../spec.md#12-collections)
- [Section 13, `readonly`](../spec.md#13-readonly)
