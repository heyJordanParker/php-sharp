--TEST--
mago compile refuses an await of a value that is no Async, and --fix removes the await
--FILE--
<?php
require __DIR__ . '/async.inc';

$source = <<<'SHARP'
namespace App;

class Page
{
    public Page(
        private string name,
    ) {}

    public async string title()
    {
        return await this.name;
    }
}
SHARP;

$root = async_project('await-of-value', $source);
echo implode("\n", async_errors($root)), "\n";
echo async_fix($root);
echo count(async_errors($root)), " errors after the fix\n";
remove_project($root);
?>
--EXPECT--
`this.name` is a string, not an Async, so there is nothing to await. Remove the `await`.
namespace App;

class Page
{
    public Page(
        private string name,
    ) {}

    public async string title()
    {
        return this.name;
    }
}
0 errors after the fix
