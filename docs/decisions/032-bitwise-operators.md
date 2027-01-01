# 32. Bitwise operators

## Decision

`|`, `&`, `^`, `~`, `<<`, `>>` and their compound forms take `int` only. A condition must be a `bool`, so `if (permissions & WRITE)` is a compile error, and `isAdmin | isOwner` is a compile error that names `||`. A shift by a negative count throws `ArithmeticError`. The bitwise operators bind tighter than comparisons, so `permissions & WRITE != 0` means `(permissions & WRITE) != 0`.

## Options

### Chosen: `int` only, with the bitwise operators above comparisons

<!-- example decision-032-chosen: statements alone 6-7
bool isAdmin = true;
bool isOwner = false;
private int stored() => 0;
-->
```csharp
const canRead = 1;
const canWrite = 2;
let permissions = this.stored() | canRead | canWrite;               // compiles
if (permissions & canWrite != 0) { … }           // compiles: means (permissions & canWrite) != 0
if ((permissions & canWrite) != 0) { … }         // compiles: the same meaning
if (permissions & canWrite) { … }                // compile error: int is not bool
const shown = isAdmin | isOwner;              // compile error: | takes int; write ||
```

A flag test reads the way it is said, with no parentheses. PHP# binds `&`, `^` and `|` differently from PHP, so a PHP expression that relied on PHP's order changes meaning. In practice, those expressions are the bug that PHP's order causes.

### Rejected: `int` only, with PHP's order

<!-- example decision-032-rejected: ignore a rejected option -->
```csharp
if (permissions & WRITE != 0) { … }     // compile error: & takes int, and WRITE != 0 is a bool; write (permissions & WRITE) != 0
if ((permissions & WRITE) != 0) { … }   // compiles
```

Every operator binds as in PHP, and the type rules turn the misparse into a compile error. Every flag test then needs its parentheses.

## Precedent

- **Chosen, every other operator:** PHP's order, which PHP#'s full table keeps.
- **Rejected, `&`, `^` and `|` below the comparisons:** PHP.

## Spec

- [Section 19, Equality, comparison and operators](../spec.md#19-equality-comparison-and-operators)
- [Section 21, Pattern matching](../spec.md#21-pattern-matching)
