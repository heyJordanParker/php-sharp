# What makes a class real

The rules that the build follows for [the design](design.md).

- **"Itself"** covers the class's own methods, those it inherits, static methods, and each object that is no effect, such as the `DriverConnection` a database creates. It ends at a call on an effect object, because that object answers for its own calls.
- **PHP that has an effect** is a call whose declaration states one. That is an `extern` line with anything but `uses none`, or an `[Import]` method with a `uses`. `uses any` counts. `emit` doesn't, because `Events` is no effect class.
- **An `[Import]` method's `uses` reaches its callers,** as an `extern` line's does.
- **A class around an effect is named for what it uses:** `RedisCache`, `RedisLocks`, `RedisRateLimits`, and `DatabaseLocks`, which keeps its locks in the app's `Database`. Every `System` class calls out of PHP# itself.
- **The build works it out where the class is compiled.** A library's record holds which of its classes are real, so a project reads none of their code.
- **A class of `tests/` or `Sharp.Testing` is never real,** as today, because a fake may write a file of its own.
- **Only a module creates a real one,** as today. Any code may create a class that isn't real, so a test can write `new RedisCache(connection)`.
- **A method of a class behind an effect may have any effect.** Code that holds the class by its own type has the effects of the method's body, as with every class.
- **Code that holds a `Cache` still has the effect `Cache`,** whatever object is behind it.
- **A test that reaches `SystemRedisConnection` always runs,** as with any real effect.

## The library

`DatabaseLocks` keeps every call of `SystemLocks`, `install(schema)` included. Every other class behind an effect loses the word and keeps its name. In `Sharp.Testing`, `FakeRedisConnection(List<Any?> replies)` gives each command the next reply, and keeps it in `commands`. The library gains `SystemRedisConnection` and `Sharp.Testing` gains `FakeRedisConnection`. No decision is added. The spec's section on effects says that the code decides, its list of standard effects gains `RedisConnection`, and `SystemLocks` becomes `DatabaseLocks` in it.

## A class that writes the disk

This store writes the disk through an `[Import]` method. Today it builds, and a test that reaches it writes the file and hears nothing:

```sharp title="app/Shop/DiskStore.sharp"
public class DiskStore : Store
{
    [Import("file_put_contents")]
    private static int write(string path, string text) uses Files;

    public override void keep(string text) => DiskStore.write("orders.txt", text);
}
```

Its code calls out of PHP#, so it is real, and the test is refused until it names `DiskStore` or a fake.
