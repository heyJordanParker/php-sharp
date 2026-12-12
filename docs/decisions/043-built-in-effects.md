# 43. The effects of PHP's built-in functions

Superseded: [section 29, Effects](../spec.md#29-effects) holds the current rule. PHP's built-in functions come declared, and the standard library's thirteen effect classes replace them for their effects, so `.sharp` code writes `files.write(…)` on the `Files` its constructor takes ([section 8, Functions](../spec.md#8-functions)).

Superseded in part by [decision 83](083-php-through-the-standard-library.md): `global.` does not exist in PHP# code, and a bare `file_put_contents(…)` names no function, as a misspelled name does. Only the standard library calls PHP's built-ins, so their declared effects reach PHP# code through the standard library's members.

Superseded in part by [decision 76](076-plain-php-functions.md): a bare call such as `file_put_contents("seen.txt", token)` below is a compile error.

Superseded in part by [decision 80](080-global-calls-of-replaced-functions.md): outside the standard library, `global.file_put_contents(…)` is a compile error too. Both name `files.write(…)` or `files.append(…)` on the `Files` your constructor takes, which has the effect `Files`.

## Decision

PHP#'s Composer package ships an `extern` declaration for every PHP built-in function, with its real effect or as pure. There is no catch-all effect. This replaces the earlier rule that every other built-in function is pure. Printing has the effect `Console`, and `exit` has the effect `Process` (decision 63).

A call into a plain PHP library with no `extern` has an unknown effect, which no `uses` accepts (decision 16). A built-in function follows the same rule, so a missing declaration is a compile error that names it.

## Options

### Chosen: strict by default

<!-- example decision-043-chosen: ignore superseded by spec section 29 -->
```csharp
public interface Formatter
{
    string format(string name);                                     // implementations must be pure
}

public class Visitor
{
    public string greet(string name) => "Hello, " + name.trim();    // compiles; pure: trim is a standard-library method
    public void remember(string token) { file_put_contents("seen.txt", token); }   // compiles; has Files
}

public class FileFormatter : Formatter
{
    public string format(string name)
    {
        file_put_contents("seen.txt", name);                        // compile error: format must be pure, and file_put_contents has the effect Files
        return name;
    }
}
```

A built-in function never passes as pure unless its declaration says so. A missing declaration shows up as a compile error, not as a silent pass.

### Rejected: pure by default, with a list of impure functions

<!-- example decision-043-rejected: ignore a rejected option -->
```csharp
public class RegionFormatter : Formatter
{
    public string format(string name) => name + " in " + getenv("AWS_REGION");   // not PHP#: passes as pure, because getenv is missing from Psalm's list
}
```

A function missing from the list passes as pure, and nothing reports it. Laws (section 28) would then reason about code that reads the environment. Psalm's list misses `getenv`, so Psalm reads `getenv("AWS_REGION")` as pure.

## Precedent

- **Rejected:** Psalm's list of impure built-in functions, which reads every function missing from it as pure.

## Spec

- [Section 8, Functions](../spec.md#8-functions)
- [Section 29, Effects](../spec.md#29-effects)
