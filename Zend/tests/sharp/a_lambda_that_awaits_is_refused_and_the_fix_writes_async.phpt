--TEST--
mago compile refuses a lambda that awaits and isn't async, and the fix writes `async` before it
--FILE--
<?php
require __DIR__ . '/async.inc';

$source = <<<'SHARP'
namespace App;

class Page
{
    public Function<Async<int>(string)> fetcher()
    {
        return (string id) => (await this.size(id)) + 1;
    }

    private async int size(string id) => 3;
}
SHARP;

$root = async_project('await-lambda', $source);
echo implode("\n", async_errors($root)), "\n";
$fixed = async_fix($root);
echo str_contains($fixed, 'return async (string id) => (await this.size(id)) + 1;') ? "the fix writes async" : $fixed, "\n";
echo implode("\n", async_errors($root)), "--\n";
remove_project($root);
?>
--EXPECT--
This lambda awaits. Write `async` before it.
Invalid return type for method `App.Page.fetcher`: expected `Function<Async<int>(string)>`, but found `Function<int(string)>`.
the fix writes async
--
