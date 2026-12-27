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

## The same cache in Effect 4.2.2

`RedisCache` is a layer that needs `RedisConnection`. A test that provides the cache and no connection doesn't type check, and the error names the connection:

```text
error TS2345: Argument of type 'Effect<string, never, RedisConnection>' is not assignable
  to parameter of type 'Effect<string, never, never>'.
```

With a fake connection provided, it type checks, and the test reads what the fake gave. The cache itself was never named as real.

## Runs of 0.24.227

On a small web app, whose test binds nothing:

- An `effect class` with an empty method is refused in the test. The same class without the word passes.
- A class without the word that calls another effect it was given is refused: "`DiskStore.keep` calls `Shelf.put`, which has the effect `Shelf`, so the pure `Store.keep` cannot accept it".
- A class without the word that calls PHP's `SplFileObject` is refused with the same error, so this direction holds already.
- A class without the word that calls PHP through a method declared `[Import] … uses Files` passes, and the file is on the disk. The build forgets that `uses`. [The design](design.md) ends this.

## The five questions

1. Yes, Effect, whole: its services, its layers, and its tests, which replace only what a layer still needs. Its type checker gives the same answer, as the run above shows.
2. Yes. Dependency injection stays .NET's: it says how long an object lives and who gets it. Effects say what an object reaches.
3. One fact: whether a class itself reaches the outside. Its code holds it, and nothing repeats it.
4. Yes. Each method's summary already holds its own effects apart from its calls.
5. Yes: a test binds what it wants, and the error names what is missing.
