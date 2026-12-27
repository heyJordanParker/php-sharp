# Ways to tell what is real in a test

- **A, chosen:** `effect` stands on the abstract class alone, and the build reads from the code which class behind it is real.
- **B:** the word stays on the real class, and the build checks it.
- **C:** A, and every class that calls PHP itself counts as real, also one with no effect above it.
- **D:** only a class behind an effect may call out of PHP#.
- **E:** a shared test module binds the ten.

| What has to be true | A | B | C | D | E |
| --- | --- | --- | --- | --- | --- |
| "name the line to write": each file names each real thing behind an effect | yes | yes | yes | yes | no |
| What is not real needs no line | yes | yes | yes | yes | no |
| "why are we typing stuff taht can easily be taken from the code" | yes | no | yes | yes | no |
| A test can put a fake in the place of what it has to name | yes | yes | no | yes | yes |
| Any class can call a PHP package, as today | yes | yes | yes | no | yes |

## Why the others lost

- **The checked word (B):** a class then holds one fact twice, and its author corrects the copy until the build is content.
- **Every class that calls PHP (C):** a payment client with no effect above it would need a line, and no fake can stand in its place. A test module refuses to bind it (`test-replaces-non-effect`).
- **Only classes behind an effect (D):** it takes away that any class may call a PHP package. The app of this Problem stores every row through one.
- **A shared module (E):** a payment provider bound there is reached by every file that names the module, and the build says nothing.

Two agents, each working alone from the facts, came to A's rule: the class's own code calls out of PHP#, and no word says so.

## The same in .NET

`HybridCache` is an abstract class, and .NET ships the class behind it. That class keeps its entries in memory and in the `IDistributedCache` that the app registered, such as Redis. It carries no mark for that. A test that wants no Redis starts the app and replaces `IDistributedCache` alone:

```csharp
builder.ConfigureTestServices(services =>
    services.AddSingleton<IDistributedCache, FakeDistributedCache>());
```

`HybridCache` runs as in the app. A test that replaces nothing uses the real Redis, and .NET says nothing. PHP# refuses it.

The Precedent of `Cache` is `HybridCache` already, and that of the container is .NET's. A concrete class carries no mark in .NET, and now none in PHP#.

An abstract class keeps `effect`. It has no code, so nothing can be read from it, and an app may add a class behind it later. Working the word out from the classes there are would change what every caller may do when somebody adds one. PHP# needs the promise for `uses` and for laws, which hold only over code that reaches nothing. .NET has neither.

## What it costs

- **A running app:** nothing. The check is part of the build, and the container is compiled as today.
- **A build:** each class's effects are worked out today, before the word is read. One yes or no for each class is stored with them.
- **Safety:** a class that reaches the outside can't be written so that the build misses it. Its code has to call PHP, and each such call has a declaration that says what it does.

## Runs of 0.24.227

On a small web app, whose test binds nothing:

- An `effect class` with an empty method is refused in the test. The same class without the word passes.
- A class without the word that calls another effect it was given is refused: "`DiskStore.keep` calls `Shelf.put`, which has the effect `Shelf`, so the pure `Store.keep` cannot accept it".
- A class without the word that calls PHP's `SplFileObject` is refused with the same error, so this direction holds already.
- A class without the word that calls PHP through a method declared `[Import] … uses Files` passes, and the file is on the disk. The build forgets that `uses`. [The design](design.md) ends this.

## The five questions

1. Yes: .NET's dependency injection, from the app's module to the test that replaces a service. The compile error is the language owner's own rule, and the word on an abstract class belongs to the language's effects, which .NET doesn't have.
2. Yes. `sharp/mago` and `Sharp.Data` both named .NET before, and now name it for the tests too.
3. One fact: whether a class itself reaches the outside. Its code holds it, and nothing repeats it.
4. Yes. Each method's summary already holds its own effects apart from its calls.
5. Yes: a test binds what it wants, and the error names what is missing.
