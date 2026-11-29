# 40. The standard library's shape

Superseded: [section 23, Namespaces and imports](../spec.md#23-namespaces-and-imports) holds the current list of standard library namespaces, such as `Json` in `Sharp.Encoding` and `Math` in `Sharp` itself, which needs no import, and [section 8, Functions](../spec.md#8-functions) holds the rule that `.sharp` code outside the standard library calls no PHP function, wrapped or not.

Superseded in part by [decision 76](076-plain-php-functions.md): every bare call of a PHP function is a compile error, and the standard library calls PHP through `global.` like any project.

## Decision

The standard library lives under one root, `Sharp`, with the standard library namespaces `Sharp.Text`, `Sharp.Math`, `Sharp.Json`, `Sharp.IO`, `Sharp.Time`, `Sharp.Net` and `Sharp.Data`. Only `Sharp` is imported by default, together with the standard library's extensions on `string`, `int`, `float`, `List`, `Map` and `Set`. A static class in a standard library namespace needs one import, such as `import Sharp.Json.Json;`.

A PHP function is reached through the type it works on, as an extension method such as `name.trim()`. Otherwise it goes through a static class in its standard library namespace, such as `Math.max(a, b)`. The compiler inlines a standard-library method whose body is one call, so `name.trim()` runs as `trim($name)`. Once the standard library wraps a PHP function, calling that function from `.sharp` code outside the standard library is a compile error that names the method. Functions not wrapped yet stay callable.

`extern` means "implemented outside PHP#", both for a plain PHP declaration and for a native body. A native body is written in Rust behind a C interface and compiled into the engine. Only the standard library declares native bodies. One generator writes the C header from the `.sharp` declarations, with a fingerprint of the native bodies, and the engine refuses a library built for another fingerprint.

## Options

### Chosen: standard library namespaces under `Sharp`, PHP functions as inlined methods, one `extern`, native bodies in the engine

<!-- example decision-040-chosen-1: ignore superseded by spec section 23 -->
```csharp
import Sharp.Json.Json;

public class Webhook
{
    public string name(string raw) => raw.trim();                            // compiles with no import: runs as trim($raw)
    public string body(Map<string, Any> payload) => Json.encode(payload);   // compiles
    public int larger(int a, int b) => Math.max(a, b);                       // compile error: Math is not imported
    public string label(string raw) => trim(raw);                            // compile error: write raw.trim()
}
```

<!-- example decision-040-chosen-2: ignore superseded by spec section 23 -->
```csharp
// in the standard library's Sharp.Json
public static class Json
{
    public static extern Map<string, Any?> decode(string json);   // compiles: the engine holds the body
}

// in app/Stubs/Mailchimp.sharp
extern Mailchimp uses Http;                                       // compiles: the same keyword for plain PHP
```

A PHP function reads as a method on its value, and each topic costs one import line. The inlined method adds no call when the program runs. One keyword covers every body that lives outside PHP#.

### Rejected: every class directly under `Sharp`, all imported

<!-- example decision-040-rejected-1: ignore a rejected option -->
```csharp
public class Webhook
{
    public string body(Map<string, Any> payload) => Json.encode(payload);   // compiles with no import
    public int larger(int a, int b) => Math.max(a, b);                       // compiles with no import
}
```

Every name the standard library adds enters every file. A file's imports no longer show which topics it uses, and each new standard-library class can be shadowed by a project class with the same name.

### Rejected: an `inline` keyword

<!-- example decision-040-rejected-2: ignore a rejected option -->
```csharp
public static class Math
{
    public static inline int max(int a, int b) => …;   // not PHP#: the author marks each method that inlines
}
```

The author marks each method by hand, and a mark can be missing or wrong. The compiler already sees which bodies are one call.

### Rejected: a second keyword for native bodies

<!-- example decision-040-rejected-3: ignore a rejected option -->
```csharp
public static native Map<string, Any?> decode(string json);   // not PHP#: a native keyword
extern Mailchimp uses Http;                                    // plain PHP keeps extern
```

Two keywords name one idea: the body lives outside PHP#.

### Rejected for now: per-package native libraries through FFI

<!-- example decision-040-rejected-4: ignore a rejected option -->
```csharp
[DllImport("libslug")]                               // not PHP#: a library import attribute
public static extern string slug(string title);
```

A call through PHP's FFI is slower than a call to a built-in function. PHP disables FFI for web requests by default, and a fault in the library crashes the process.

## Precedent

- **Chosen, native bodies:** PHP's own built-in functions.

## Spec

- [Section 8, Functions](../spec.md#8-functions)
- [Section 23, Namespaces and imports](../spec.md#23-namespaces-and-imports)
- [Section 29, Effects](../spec.md#29-effects)
