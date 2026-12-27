# What makes a class real

The rules that the build follows for [the design](design.md).

- **"Itself"** covers the class's own methods, those it inherits, static methods, and each object that is no effect, such as the `DriverConnection` a database creates. It ends at a call on an effect object, because that object answers for its own calls.
- **PHP that has an effect** is a call whose declaration states one. That is an `extern` line with anything but `uses none`, or an `[Import]` method with a `uses`. `uses any` counts. `emit` doesn't, because `Events` is no effect class.
- **An `[Import]` method's `uses` reaches its callers,** as an `extern` line's does.
- **Each `System` class of the library is an effect class, and each class around an effect is named for what it uses:** `RedisCache`, `RedisLocks`, `RedisRateLimits`, and `DatabaseLocks`, which keeps its locks in the app's `Database`.
- **The check runs where the class is compiled.** The library's classes are checked when PHP# is built, so a project trusts their word and reads none of their code.
- **It refuses nothing in `tests/` and `Sharp.Testing`,** where a fake may write a file of its own.
- **Code that holds a `Cache` still has the effect `Cache`,** whatever object is behind it.
- **A test that reaches `SystemRedisConnection` always runs,** as with any real effect.

## The library

`DatabaseLocks` keeps every call of `SystemLocks`, `install(schema)` included. In `Sharp.Net`, `RedisRateLimits` loses the word too. In `Sharp.Testing`, `FakeRedisConnection(List<Any?> replies)` gives each command the next reply, and keeps it in `commands`. The library gains `SystemRedisConnection` and `Sharp.Testing` gains `FakeRedisConnection`. No decision is added. The spec's section on effects gets the two meanings above, its list of standard effects gains `RedisConnection`, and `SystemLocks` becomes `DatabaseLocks` in it.

## The word is missing

A class that calls PHP itself and lacks the word is refused. This store writes the disk through an `[Import]` method, and today it builds:

```sharp title="app/Shop/DiskStore.sharp"
public class DiskStore : Store
{
    [Import("file_put_contents")]
    private static int write(string path, string text) uses Files;

    public override void keep(string text) => DiskStore.write("orders.txt", text);
}
```

```text
error[incompatible-effects]: `DiskStore.keep` calls `DiskStore.write`, which has the effect `Files`.
   = Help: It reaches the outside itself, so declare it `public effect class DiskStore`.
```

With the word it builds, and a test that reaches it has to name it.
