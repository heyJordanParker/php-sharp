# 39. Replacing `(array)` and `(object)`

Superseded in part: [section 24, Built-in types and `Any`](../spec.md#24-built-in-types-and-any) holds the current rule for a struct's `parse`, which gives a `Result`, so the first example below no longer compiles as written.

## Decision

`(array)` and `(object)` are compile errors, each naming its replacement. A struct's `parse` and `tryParse` read an object's public properties as well as a `Map<string, Any?>`. The standard library's `List.wrap(T|List<T> value)` wraps a value in a list, and the checker refuses it when `T` could itself be a list. A JSON object is a `Map` literal for a one-off payload, or a declared struct for a shape that repeats. `Json.encode` encodes by the value's PHP# type, so a `Map` is a JSON object and a `List` is a JSON array wherever it is, below an `Any` too, even when empty (decision 48).

## Options

### Chosen: a struct's `parse` reads an object

<!-- example decision-039-chosen-1: ignore superseded by spec section 24 -->
```csharp
OrderRow order = OrderRow.parse(row);             // compiles; runs: throws "id: expected int, got string 'abc'"
```

The object's data is checked once, field by field, and arrives typed.

### Rejected: a dynamic `Map.fromObject`

<!-- example decision-039-rejected-1: ignore a rejected option -->
```csharp
Map<string, Any?> values = Map.fromObject(row);   // not PHP#: every field stays unchecked until something reads it
```

Every field stays `Any?` until code checks it, where `parse` checks every field at once and names each bad one.

### Chosen: `List.wrap`

<!-- example decision-039-chosen-2: statements alone 2
string|List<string> value = "sale";
List<int> numbers = [1, 2];
-->
```csharp
List<string> tags = List.wrap(value);             // compiles: value is string|List<string>
List<List<int>> rows = List.wrap(numbers);        // compile error: T is List<int>, itself a list; write numbers is List<int> one ? [one] : numbers
```

The common case, a value that is never itself a list, is one call. The checker refuses the case where wrapping would guess.

### Rejected: the `is` idiom alone

<!-- example decision-039-rejected-2: ignore a rejected option -->
```csharp
List<string> tags = value is string one ? [one] : value;   // compiles, as the only way to write it
```

Every call site repeats the idiom, even when the value can never be a list.

### Chosen: a `Map` literal or a struct, encoded by type

<!-- example decision-039-chosen-3: statements
import Sharp.Encoding.Json;
string email = "ada@example.com";
-->
```csharp
string json = Json.encode(["id": 1, "email": email]);   // compiles; runs: {"id":1,"email":"…"}
Map<string, int> none = [:];
Json.encode(none);                                       // runs: {}
```

A `Map` is an engine object the engine tells apart from a `List`, so an empty `Map`, or one whose keys run from 0 to n, still encodes as a JSON object, where PHP's `json_encode` of an array would give `[]`.

### Rejected: anonymous objects

<!-- example decision-039-rejected-3: ignore a rejected option -->
```csharp
const payload = new { id: 1, email: email };            // not PHP#: an anonymous type
```

It adds a new kind of type, one with no name, beside classes, structs and `Map`s.

## Precedent

- **Chosen, `List.wrap`:** Laravel's `Arr::wrap`.

## Spec

- [Section 10, Structs](../spec.md#10-structs)
- [Section 24, Built-in types and `Any`](../spec.md#24-built-in-types-and-any)
