# Ways to tell what is real in a test

## Why the others lost

- **The word goes:** two agents, each working alone, came to this way. A plain class that calls PHP itself, such as a payment client, then counts as real too. It extends no effect, so no fake can stand in its place, and a test module refuses to bind it (`test-replaces-non-effect`).
- **A shared module:** a payment provider bound there is reached by every file that names the module, and the build says nothing.

## Runs of 0.24.227

On a small web app, whose test binds nothing:

- An `effect class` with an empty method is refused in the test. The same class without the word passes.
- A class without the word that calls another effect it was given is refused: "`DiskStore.keep` calls `Shelf.put`, which has the effect `Shelf`, so the pure `Store.keep` cannot accept it".
- A class without the word that calls PHP's `SplFileObject` is refused with the same error, so this direction holds already.
- A class without the word that calls PHP through a method declared `[Import] … uses Files` passes, and the file is on the disk. The build forgets that `uses`. [The design](design.md) ends this.
