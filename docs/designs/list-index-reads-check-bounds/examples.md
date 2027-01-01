# List Index Bounds Examples & Error Messages

## Example Diagnostics

### Unproven call-result read (`arguments()[1]`)

```text
error: still to show for the list read this.environment.arguments()[1]:
       1 < this.environment.arguments().count()
   = Help: Read it with `this.environment.arguments().getOrNull(1)`, or put `this.environment.arguments()` in a local and check its `count()` first.
```

### Unproven local read (`items[i]`)

```text
error: still to show for the list read items[i]:
       0 <= i && i < items.count()
   = Help: Read it with `items.getOrNull(i)`, or check it first: `if (0 <= i && i < items.count()) { … }`
```

### Unproven negative literal read (`items[-1]`)

```text
error: still to show for the list read items[-1]:
       0 <= -1
   = Help: Read it with `items.getOrNull(-1)`, or check it first: `if (0 <= -1) { … }`
```

### Unproven write (`items[i] = value`)

```text
error: still to show for the list write items[i]:
       0 <= i && i < items.count()
   = Help: Check it before the write: `if (0 <= i && i < items.count()) { … }`, or append with `items.add(…)`.
```

## Proven Patterns That Compile Cleanly

- Explicit guard: `if (i >= 0 && i < items.count()) { use(items[i]); }`
- Non-empty check: `if (items.isNotEmpty()) { use(items[0]); }` and `if (!items.isEmpty()) { use(items[0]); }`
- Ascending loop: `for (let i = 0; i < items.count(); i++) { use(items[i]); }`
- Descending loop: `for (let i = items.count() - 1; i >= 0; i--) { use(items[i]); }`
- Pure count local: `const n = items.count(); for (let i = 0; i < n; i++) { use(items[i]); }`
- Caller `when` precondition: `public T at(List<T> items, int i) when i >= 0 && i < items.count() => items[i];`
- Count-preserving element writes: `if (bytes.count() >= 16) { bytes[6] = ...; bytes[8] = ...; }`
- Known-length literals and class constants: `const pair = ["a", "b"]; pair[1];` and `Billing.PLANS[0];`
- Tuples (`[string, float]`): `pair[0]`, `pair[1]` (not a `List`, `tuple_names.is_some()`).

## Repository Migration Targets (~40 files in `sharp/composer/library/Sharp/`)

- `sharp/composer/library/Sharp/ListMembers.sharp`: add `first()` (`when items.isNotEmpty()`), 0-arg `firstOrNull()`, `singleOrNull()`, and `when` preconditions on `last`, `removeFirst`, `removeLast`, `removeAt`, `set`, `insert`, `slice`, `chunked`, `windowed`, `min`, `max`, `minBy`, `maxBy`; migrate `binarySearch` and `partitionPoint`.
- `sharp/composer/library/Sharp/Analysis/Analyzer/Codebase.sharp` (~20 `this.multipleX([name])[0]` reads): give these one proven helper where the analyzer host's reply is read (checking reply count matches request count and throwing `ProtocolViolationException` otherwise).
- `sharp/composer/library/Sharp/Testing/FakeAnswers.sharp`, `JsonSchema.sharp`, `Jobs/Jobs.sharp`, `Analysis/Type.sharp`, `Data/ModelSchema.sharp`, `Data/EntityColumn.sharp`, `Data/DbContext.sharp`: migrate to `firstOrNull()`, `singleOrNull()`, and `first()`.
- Remaining ~30 `sharp/composer/library/Sharp/` files (`Globalization/Localizer.sharp`, `Random.sharp`, `Data/MigrationSource.sharp`, `Data/Query.sharp`, `Data/Database.sharp`, `Commands.sharp`, `SystemHttp.sharp`, `SystemProcess.sharp`, etc.): migrate to proven guards, list patterns (`is [a, ...rest]`), `first()`, `firstOrNull()`, or `getOrNull()`.
- `docs/spec.md` (Section 12 and Section 35 `arguments()[1]` example)
- `sharp/mago/crates/analyzer/tests/sharp.rs` (`a_list_read_takes_any_int_index_under_strict_list_index_checks`) and `Zend/tests/sharp/`
