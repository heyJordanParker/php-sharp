# Ways to tell what is real in a test

- **A, chosen:** today's design, with the third kind of class and a checked word.
- **B, from scratch:** only an effect class may call out of PHP#, and a plain class that does is a compile error.
- **C:** the word goes, and the build works out alone what is real.
- **D:** a shared test module binds the ten.

| What has to be true | A | B | C | D |
| --- | --- | --- | --- | --- |
| "name the line to write": each file names each real thing it reaches | yes | yes | yes | no |
| What is not real needs no line | yes | yes | yes | no |
| "the ONLY way": a wrong declaration is a compile error | yes | yes | no | no |
| A test can put a fake in the place of whatever is real | yes | yes | no | yes |
| Any class can call a PHP package, as today | yes | no | yes | yes |

**From scratch comes out as A plus one ban.** B has the same three kinds, the same modules and the same fakes. It also forbids a plain class to call a PHP package, which the app of this Problem does for every row it stores. So the design of 11-19 stands, and one rule of it changes.

## Why the others lost

- **From scratch (B):** it takes away that any class may call a PHP package, which the spec gives. The app of this Problem stores every row through one.
- **The word goes (C):** a plain class that calls PHP itself, such as a payment client, then counts as real too. It extends no effect, so no fake can stand in its place, and a test module refuses to bind it (`test-replaces-non-effect`).
- **A shared module (D):** a payment provider bound there is reached by every file that names the module, and the build says nothing.

Two agents, each working alone from the facts, came to the same rule as A for what is real: the class's own code calls out of PHP#. Both let the word go.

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
3. One fact: whether a class itself reaches the outside. Its code holds it, and the word shows it.
4. Yes. Each method's summary already holds its own effects apart from its calls.
5. Yes: one word, with one meaning.
