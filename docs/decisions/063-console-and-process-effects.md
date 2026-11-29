# 63. The effects of printing and `exit`

Superseded: [section 29, Effects](../spec.md#29-effects) holds the current rule. `Console` and `Process` are effect classes a constructor takes, so a class prints with `console.write(…)` and exits with `process.exit(…)`, and no PHP function is called from `.sharp` code ([section 8, Functions](../spec.md#8-functions)).

Superseded in part by [decision 83](083-php-through-the-standard-library.md): `global.` does not exist in PHP# code, and a bare `printf(…)`, `fwrite(…)` or `exit(1)` names no function, as a misspelled name does, with no message that names a member to write. Inside the standard library, `global.fwrite` keeps both `Console` and `Files`.

Superseded in part by [decision 76](076-plain-php-functions.md): a bare call such as `printf(…)`, `fwrite(…)` or `exit(1)` below is a compile error. A bare `STDERR` or `PHP_EOL` is a compile error too, and the constant is written `global.STDERR`.

Superseded in part by [decision 80](080-global-calls-of-replaced-functions.md): outside the standard library, the call through `global` is a compile error too. Each names the member of `Console` or `Process` to write: `console.write(…)` for `printf`, `console.write(…)` or `console.writeError(…)` for `fwrite`, and `process.exit(…)` for `exit`. Inside the standard library, `global.fwrite` has both `Console` and `Files`, because the handle it takes can be a terminal or a file.

## Decision

Printing has the effect `Console`, and `exit` has the effect `Process`. This replaces "`Php` until the standard library wraps them" (decision 34). `Console` covers standard output and standard error, which includes `printf` and `fwrite(STDOUT|STDERR, …)`. `Files` covers every other file. `Process` covers `exit`. `Console` and `Process` join the standard library's list of standard effects.

## Options

### Chosen: `Console` and `Process`

<!-- example decision-063-chosen: ignore superseded by spec section 29 -->
```csharp
public class Prune
{
    public static void report(int pruned) { printf("Pruned %d carts" + PHP_EOL, pruned); }   // compiles; has Console
    public static void warn() { fwrite(STDERR, "Prune is slow" + PHP_EOL); }                // compiles; has Console, not Files
    public static void fail() { exit(1); }                                                   // compiles; has Process
}

public interface Formatter
{
    string format(string name);                                                              // implementations must be pure
}

public class LoudFormatter : Formatter
{
    public string format(string name) { printf(name); return name; }                         // compile error: format must be pure, and printf has the effect Console
}
```

The effect names what the call does. A method that prints and a method that ends the process show different effects, and neither looks like a call into unknown PHP code.

### Rejected: `Php` until the standard library wraps them

<!-- example decision-063-rejected: ignore a rejected option -->
```csharp
public static void report(int pruned) { printf("Pruned %d carts" + PHP_EOL, pruned); }       // compiles; has Php
```

`Php` means "calls PHP code the checker cannot see into". Printing would share that effect with every unclassified built-in function, so a signature could not say that a method only prints.

## Precedent

- **Rejected:** decision 34's interim rule.

## Spec

- [Section 8, Functions](../spec.md#8-functions)
- [Section 29, Effects](../spec.md#29-effects)
