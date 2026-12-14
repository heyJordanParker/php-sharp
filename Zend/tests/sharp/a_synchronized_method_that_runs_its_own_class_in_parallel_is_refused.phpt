--TEST--
mago compile refuses a synchronized method that passes calls to its own class to Async.parallel
--FILE--
<?php
require __DIR__ . '/async.inc';

$source = <<<'SHARP'
namespace App;

public synchronized final class Page
{
    public async int load() => 1;

    public async int save() => 2;

    public async void refresh()
    {
        await Async.parallel(this.load(), this.save());
    }
}
SHARP;

$root = async_project('a-synchronized-method-that-runs-its-own-', $source);
echo implode("\n", async_errors($root)), "\n";
remove_project($root);
?>
--EXPECT--
`refresh` runs `this.load()` and `this.save()` of its own synchronized class in `Async.parallel`, so they would interleave inside it. Await them one after the other, or move them to another object.
