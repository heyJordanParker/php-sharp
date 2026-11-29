# 27. Map keys

Superseded in part: [section 10, Structs](../spec.md#10-structs) holds the current rule for a key's JSON text. `Json.encode` writes a `Map` key of a struct backed by `string` or `int`, as `: string` after its name, and refuses any other struct key, so the `toString()` example below no longer compiles as written.

## Decision

A `Map` key, and a `Set` element, is anything with `==` and `hash()`: an `int`, a `float`, a `string`, a `bool`, `null`, an enum, any struct, by its whole value, with nothing declared, or a class that declares `operator ==` with `hash()`. A `Map` keeps each key as itself and finds it by its `==` and `hash()`, so `counts[status]` runs as `$counts[$status]`. Two structs are one key when they are `==`. A struct that holds a class instance, at any depth, can't key a `Map`. A loop over the `Map` gives each key as the key type, as in `for (const [status, n] of counts)`, with the type written or not. Plain PHP receives a `Map` as a PHP array wherever it gets one, except where only an object fits. A `Map` keyed by an object reaches it as the `Map` itself, and is refused where a parameter names `array`. A `Map` two of whose keys would be one PHP array key, as `5` and `"5"` are, throws where it crosses, and never drops an entry. A struct gets JSON key text only from its `toString()`, so `Json.encode` of a `Map` keyed by a struct without `toString()` is a compile error. `keys()` and `entries()` on such a `Map` are not specified yet.

## Options

### Chosen: any struct is a key by its whole value

<!-- example decision-027-chosen-1: statements alone 17
import Sharp.Time.Date;
public class Booking { }
-->
```csharp
public struct Username
{
    public Username(public string value { get; }) { }
}
Map<Username, Order> byUser = [:];                  // compiles: nothing declared

public struct Slot
{
    public Slot(public Date day { get; }, public int hour { get; }) { }
}
Map<Slot, Booking> bookings = [:];                  // compiles: two fields key together

public struct Cart
{
    public Cart(public Customer owner { get; }) { }  // Customer is a class
}
Map<Cart, int> totals = [:];                        // compile error: Cart holds a Customer, a class instance
```

A struct is a value already (section 10), and `==` already compares it field by field (section 19), so its whole value is the key. Nothing is written to make it one. The language owner ruled this on 2026-10-12.

### Chosen: a struct holding a class instance can't key a `Map`

A struct keys by its whole value, so every field it holds needs `==` and `hash()` by value, and a class instance has neither. Section 19's `Set`, which hashes an object by its class's `hash()`, decides any later extension.

### Chosen: JSON key text comes only from `toString()`

<!-- example decision-027-chosen-2: ignore superseded by spec section 10
import Sharp.Encoding.Json;
import Sharp.Time.Date;
public class Booking { }
public struct Slot { public Slot(public Date day { get; }, public int hour { get; }) { } }
Map<Username, int> byUser = [:];
Map<Slot, Booking> bookings = [:];
-->
```csharp
public struct Username
{
    public Username(public string value { get; }) { }
    public string toString() => this.value;
}
Json.encode(byUser);                                // {"ada":{…}}: the key text is toString()
Json.encode(bookings);                              // compile error: Slot declares no toString(), so its key has no JSON text
```

A JSON object's key is text, and a struct has no single text of its own. `toString()` names it, so the text a reader sees is the one the code chose.

### Chosen: a key is stored as itself

<!-- example decision-027-chosen-3: statements
Status status = Status.from("paid");
-->
```csharp
Map<Status, int> counts = [:];
counts[status] = 1;                                 // compiles; runs: $counts[$status] = 1, the Sharp\Map holds the Status case
Map<string, int> stock = ["5": 1];                  // compiles; "5" stays a string, where a PHP array holds the int 5
```
<!-- run decision-027-chosen-3
counts.count();   // 1
-->

A `Map` runs as a `Sharp\Map` object, which keeps each key as itself and finds it by its `==` and `hash()`. An enum key stays its case, an all-digit string stays a string, and a struct key stays the struct. Plain PHP receives a PHP array of backing values and strings wherever it gets the `Map`, spec section 12, and the `Sharp\Map` itself where only an object fits and where a key has no PHP array form. A `Map` of any other key type, `int|string` included, crosses as its array. Where two of its keys would be one PHP array key, as `5` and `"5"`, or a backed enum case and its backing value, the crossing throws a `ValueError` that names both keys, since a PHP array would keep one entry and drop the other. Only the keys the `Map` holds show this, so the check runs where it crosses: the array came out with fewer entries than the `Map`. A PHP array plain PHP passes or writes back crosses into the `Map`, each backing value made its case and each key of a `string` key type made a string again.

### Chosen: a key arrives as its type, from the checker's types

<!-- example decision-027-chosen-4: statements
Map<Status, int> counts = [:];
List<Order> orders = [];
-->
```csharp
for (const [status, n] of counts) { … }                      // compiles; status arrives as a Status
for (const [Status status, int n] of counts) { … }           // compiles; writing the type stays allowed
const byStatus = orders.groupBy(o => o.status);              // Map<Status, List<Order>>, inferred
for (const [status, group] of byStatus) { … }                // compiles; status arrives as a Status
```

The `Map` stores the case itself, so a loop gives it back as it was stored, for a declared `Map` and an inferred one alike, with no conversion.

### Rejected: a struct declares a backing value with the enum header

<!-- example decision-027-rejected-1: ignore a rejected option -->
```csharp
public struct Username : string
{
    public Username(public string value { get; }) { }
}
Map<Username, Order> byUser = [:];                  // keyed by username.value
```

This was the rule until 2026-10-12. The language owner rejected the header: "I'm not a massive fan of public struct Pair : string". It also made a key of only one field, so a struct of two fields needed a hand-built text key.

### Rejected: a fixed field name, or a one-field limit

<!-- example decision-027-rejected-2: ignore a rejected option -->
```csharp
public struct Username
{
    public Username(public string value { get; }) { }   // only a field named value could key a Map
}
public struct Slot
{
    public Slot(public Date day { get; }, public int hour { get; }) { }
}
Map<Slot, Booking> bookings = [:];                  // compile error under a one-field limit
```

The language owner rejected both on 2026-10-12. Either makes a field's name or count decide whether a value can be a key, which no other rule of a struct depends on.

### Rejected: a key through `toString()`

<!-- example decision-027-rejected-3: ignore a rejected option -->
```csharp
Map<Slot, Booking> bookings = [:];                  // keyed by slot.toString()
for (const [slot, booking] of bookings) { … }       // runs: slot is the text, not a Slot
```

A text key reads back as text, so the `Map` loses the key's type, and two structs that print the same text become one key. `toString()` keeps one job: the JSON text of a key.

### Rejected: the loop names the key's type

<!-- example decision-027-rejected-4: ignore a rejected option -->
```csharp
for (const [Status status, int n] of counts) { … }   // compiles
for (const [status, n] of counts) { … }              // compile error: name the key's type: write const [Status status, int n]
```

This was the rule while each file compiled alone. The type written in the loop was the only way the engine learned to rebuild the key. Decision 29 removed that limit.

### Rejected: only a declared key type reaches the engine

<!-- example decision-027-rejected-5: ignore a rejected option -->
```csharp
Map<Status, int> counts = [:];                       // a written type the engine could carry
const byStatus = orders.groupBy(o => o.status);      // Map<Status, List<Order>>, inferred: the engine never sees Status
for (const [status, group] of byStatus) { … }        // runs: status is the string "open", not a Status
```

A `Map` built by `groupBy` or any other inferred call would hand back its keys as plain values.

### Rejected: a user-defined conversion operator

<!-- example decision-027-rejected-6: ignore a rejected option -->
```csharp
public static implicit operator string(Username u) => u.value;   // not PHP#: a conversion the call never shows
byUser[username] = order;                                        // compiles; runs: converts silently, and keys() gives strings, not Usernames
```

The conversion goes one way, so the `Map` loses the key's type, and every call site can hide a conversion. PHP# has no user-defined conversion operators, so a type converts only through a property or method it declares, such as `username.value`.

### Rejected: keys limited to `int|string`

<!-- example decision-027-rejected-7: ignore a rejected option -->
```csharp
Map<Status, int> counts = [:];             // compile error: a Map's keys are int or string
Map<string, int> counts = [:];
counts[status.value] = 1;                  // compiles
for (const [key, n] of counts) { … }       // compiles; key is a string, not a Status
```

Every read and write converts by hand, and a key read back loses its type.

## Precedent

- **Rejected, keys limited to `int|string`:** PHP's own arrays, which refuse an enum or an object as a key.

## Spec

- [Section 10, Structs](../spec.md#10-structs)
- [Section 12, Collections](../spec.md#12-collections)
- [Section 17, Loops](../spec.md#17-loops)
- [Section 19, Equality, comparison and operators](../spec.md#19-equality-comparison-and-operators)
- [Section 20, Enums](../spec.md#20-enums)
- [Section 24, Built-in types and `Any`](../spec.md#24-built-in-types-and-any)
- [Section 27, PHP# files](../spec.md#27-php-files)
