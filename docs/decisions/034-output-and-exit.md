# 34. Output and exit

Superseded: [section 29, Effects](../spec.md#29-effects) holds the current rule. Output and exit go through the standard library's `Console` and `Process`, which a class takes through its constructor, and no PHP function is called from `.sharp` code ([section 8, Functions](../spec.md#8-functions)).

Superseded in part by [decision 83](083-php-through-the-standard-library.md): `global.` does not exist in PHP# code, and a bare `printf(…)`, `fwrite(…)`, `exit(1)` or `die(…)` names no function, as a misspelled name does, with no message that names a member to write. Output and exit go through `Console` and `Process` alone.

Superseded in part by [decision 76](076-plain-php-functions.md): a bare call such as `fwrite(…)`, `exit(1)` or `printf(…)` below is a compile error. A bare `STDERR` or `PHP_EOL` is a compile error too, and the constant is written `global.STDERR`. A statement after a call that never returns never runs, which [decision 77](077-unreachable-statements.md) makes a compile error.

Superseded in part by [decision 80](080-global-calls-of-replaced-functions.md): outside the standard library, the call through `global`, as `global.exit(1)` or `global.printf(…)`, is a compile error too. The standard library's effect classes (spec section 29) carry output and exit, so each error names the member to write: `console.write(…)` for `printf`, `console.write(…)` or `console.writeError(…)` for `fwrite`, and `process.exit(…)` for `exit`. The error for `global.die` names `console.writeError(text)`, then `process.exit(1)`.

Superseded in part by the language owner's ruling of 10-18: a form PHP# never writes fails as a typo does, so `echo` and `print` are parse errors, and `die` is a plain name, so `die("…")` calls a function that does not exist.

## Decision

Output and exit are function calls only. `echo` and `print` are removed, with a compile error that names `printf` or `fwrite`. `die` is removed, with a compile error that says to write the message to STDERR, then `exit(1)`, because `die("…")` exits with status 0. `exit(code)` stays as PHP 8.4's built-in function. It skips `finally` blocks, and has the effect `Process`, while printing has the effect `Console` (decision 63).

## Options

### Chosen: function calls only

<!-- example decision-034-chosen: ignore superseded by spec section 29 -->
```csharp
fwrite(STDERR, "Prune failed" + PHP_EOL);    // compiles
exit(1);                                     // compiles; runs: ends the process with status 1, skipping every finally block
printf("Pruned %d carts" + PHP_EOL, pruned); // compiles
echo "Pruned";                               // parse error
die("Prune failed");                         // compile error: there is no function die
```

Every way to write output or end the process is an ordinary call, so the effect system sees it, and no form reports success while it prints a failure.

### Rejected: PHP's forms as they are

<!-- example decision-034-rejected: ignore a rejected option -->
```csharp
echo "Pruned";                               // not PHP#: a statement, not a call
die("Prune failed");                         // not PHP#: prints the message, then exits with status 0
```

`die("…")` reports success to the shell and to CI while it prints a failure, and `echo` and `print` are statements, which the effect system would need its own rule for.

## Precedent

- **Rejected:** PHP's `echo`, `print` and `die`.

## Spec

- [Section 8, Functions](../spec.md#8-functions)
- [Section 29, Effects](../spec.md#29-effects)
