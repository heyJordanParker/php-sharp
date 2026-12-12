# 47. `List.remove(value)`

## Decision

`List.remove(value)` removes the first element equal to `value` by `==` (section 19), renumbers the list, and returns `bool`: true when it removed one. A `List` whose element type has no `==` cannot call `remove` (section 12).

## Options

### Chosen: the first equal element, and a `bool`

<!-- example decision-047-chosen: statements
string present = "a";
string absent = "z";
-->
```csharp
List<string> tags = ["a", "b", "a"];
tags.remove(present);                 // compiles; runs: true, and tags is ["b", "a"]
tags.remove(absent);                  // compiles; runs: false, and tags is unchanged
```
<!-- run decision-047-chosen
tags;                                 // ["b", "a"]
-->

One call removes one element, and the result says whether there was one to remove. Removing every equal element stays one line, with `filter`.

### Rejected: every equal element

<!-- example decision-047-rejected: ignore a rejected option -->
```csharp
tags.remove("a");                     // not PHP#: removes both "a" elements, and tags is ["b"]
```

Code that means to drop one of two equal elements, such as one of two identical cart lines, has no way to say so.

## Spec

- [Section 12, Collections](../spec.md#12-collections)
- [Section 19, Equality, comparison and operators](../spec.md#19-equality-comparison-and-operators)
