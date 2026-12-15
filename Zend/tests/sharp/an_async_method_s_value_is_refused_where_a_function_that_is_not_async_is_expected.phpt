--TEST--
mago compile refuses the value of an async method where a Function that is not async is expected, naming both types and the fix, and compiles it where a Function<Async<T>(…)> is expected
--FILE--
<?php
require __DIR__ . '/async.inc';

$source = <<<'SHARP'
namespace App;

class Page
{
    public async int limit(int count) => count;

    public int run(Function<int(int)> filter) => 0;

    public async int runAsync(Function<Async<int>(int)> filter) => await filter(1);

    public int refused() => this.run(this.limit);

    public async int accepted() => await this.runAsync(this.limit);
}
SHARP;

$root = async_project('async-method-value', $source);
echo implode("\n", async_errors($root)), "\n";
remove_project($root);
?>
--EXPECT--
`this.limit` is a `Function<Async<int>(int)>`, since a call of an `async` method gives an `Async`, so it is no `Function<int(int)>`. Declare the type `Function<Async<int>(int)>` where it goes, and await its call.
