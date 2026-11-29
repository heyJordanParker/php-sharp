# 24. Parsing a payload into a struct

Superseded in part: [section 24, Built-in types and `Any`](../spec.md#24-built-in-types-and-any) holds the current rule. `parse` gives a `Result`, and `tryParse` is gone, so the example below no longer compiles as written.

## Decision

Every struct has a static `parse`, which reads a `Map<string, Any?>` or an object's public properties (decision 39) and throws one error that lists every bad field, and a static `tryParse`, which gives null. Every PHP# class gets them the same way, by its main constructor's parameters and then every property an object initializer may set. The keys are the main constructor's parameter names, and `[Key("…")]` renames one.

The same declaration governs writing: `Json.encode` writes a struct or a class by the fields its `parse` reads, each under its key, so `Json.decode` reads back what `Json.encode` wrote. One engine reader builds every value, for a type's `parse`, `Json.decode<T>`, `Query.decode<T>` and a family's `parse` (spec section 10).

## Options

### Chosen: every struct parses, with no opt-in

<!-- example decision-024-chosen: ignore superseded by spec section 24 -->
```csharp
public struct RenewRequest
{
    public RenewRequest(
        public int customerId { get; },
        [Key("plan_code")] public Plan plan { get; },
        public string? coupon { get; },
    ) { }
}

RenewRequest request = RenewRequest.parse(payload);     // throws: "customerId: expected int, got string 'abc'; plan_code: missing"
RenewRequest? maybe = RenewRequest.tryParse(payload);   // null on any bad field
```

- A nested struct parses the same way.
- A `List` checks each element.
- An enum parses from its value.
- A missing key for a `T?` parameter reads as null.

The names follow `Int.parse` and `Int.tryParse`, so one pair of names covers parsing everywhere. One error lists every bad field, so a caller fixes the whole payload at once.

`Key` names what the attribute does: a struct reads a `Map`, and the attribute renames the key a parameter reads. A project with its own `Key` renames one of them on import, as in `import Cache.Key as CacheKey;` (section 23).

### Rejected: opt in with an attribute

<!-- example decision-024-rejected: ignore a rejected option -->
```csharp
[Parseable]                                             // not PHP#: an opt-in marker
public struct RenewRequest
{
    public RenewRequest(public int customerId { get; }) { }
}

RenewRequest request = RenewRequest.parse(payload);     // compile error without [Parseable]
```

Every struct that receives outside data needs the marker first, and a struct without it cannot be parsed.

## Precedent

- **Chosen:** PHP's Valinor, which reads any type with no opt-in.
- **Rejected, opt in with an attribute:** spatie/laravel-data.

## Spec

- [Section 10, Structs](../spec.md#10-structs)
- [Section 23, Namespaces and imports](../spec.md#23-namespaces-and-imports)
