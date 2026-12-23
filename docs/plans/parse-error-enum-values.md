# Plan: a parse error names an enum's values

## Problem

A PHP# API answers a wrong request with its parse error, and the sender can't correct the request from it. `Json.parse<Headline>` of `{"text":"Hi","level":"H7"}` gives `level: expected App.HeadingLevel, got string 'H7'` on 0.24.106. The sender never sees PHP#'s name for the enum. A family's wrong tag already lists what it takes: `type: expected bank or card, got string 'cash'`.

Requirements:
- The message names what would have been read. Root: the Source, #th_pb7swffhgopk-2wc9pj, gap 1.
- One form for every closed set of values. Root: a family's message, which the spec states.

## Modules

The engine, `ext/sharp`, where `parse` runs, and `docs/spec.md`. Neither has Module files. Overlaps: none.

## Capability changes

None. `parse` already names each bad part.

## UX changes

```diff
- level: expected App.HeadingLevel, got string 'H7'
+ level: expected h1 or h2, got string 'H7'
```

| The field's type | A wrong value reads |
| --- | --- |
| an enum over `string` | `expected h1 or h2, got string 'H7'` |
| an enum over `int` | `expected 1, 2 or 3, got int 7` |
| `HeadingLevel?` | `expected h1, h2 or null, got string 'H7'` |
| `List<HeadingLevel>` | `[2] expected h1 or h2, got string 'H7'`, at the element's path as today |
| a machine stored as its case's value | `expected active or closed, got string 'gone'` |
| a union with an enum in it | the type's text, as today, since the other members have no list |

Every value is listed, in the order the enum declares them, as a family lists its own.

## Precedent

This engine's own family error, `sharp_read_variant`, which the spec states in section 10 and which copies Rust's serde: an unknown variant gives `unknown variant 'cash', expected 'bank' or 'card'`.

## Architecture

```text
ext/sharp/sharp.c      edit: one function writes "expected a, b or c", and a family, an enum and a machine use it
Zend/tests/sharp/      edit: data_in_out.phpt, the table above as rows
docs/spec.md           edit: section 10's line on enums
```

- The list is written only for a value that `parse` reads: `Json.parse`, `Query.parse`, a struct's and a class's `parse`, and `typeof(T).parse`. They share one read, so they agree by construction.
- **Where plain PHP hands a value to typed PHP# code, the type's name stays:** `expected App.HeadingLevel, got string 'h1'`. No value is read there. The enum object itself is what was missing, and `h1` in that list would be wrong advice.
- The spec's line becomes: "An enum parses from its value, and a value that no case has is a problem that lists the values: `level: expected h1 or h2, got string 'H7'`."

Rejected: the enum's name beside the list, `expected App.HeadingLevel (h1 or h2)`. The sender of the JSON has no use for it, and a family's message doesn't have it.

## Verification

`Zend/tests/sharp/data_in_out.phpt` holds each row of the table, the int, optional, list and machine rows through `Json.parse`, the first row through `Query.parse`, a struct's `parse` and `typeof(T).parse`, and the value handed from plain PHP. It fails on the code before this change with the enum's name in each row.

## Done when

Before the push to `master`, on the `sharp` its CI run built:
1. Each row of the table prints its text through `Json.parse`. The first row does through `Query.parse`, a struct's `parse` and `typeof(T).parse` too.
2. A value of the enum's name handed from plain PHP still reads `expected App.HeadingLevel, got string 'h1'`.
3. A `fix:` commit with its changelog.
