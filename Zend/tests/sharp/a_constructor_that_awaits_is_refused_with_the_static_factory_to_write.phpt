--TEST--
mago compile refuses an await in a constructor, names the awaited call, and its fix changes nothing
--FILE--
<?php
require __DIR__ . '/async.inc';

$source = <<<'SHARP'
namespace App;

class Page
{
    private string label;

    public Page()
    {
        this.label = await this.load();
    }

    private async string load() => "7";

    public string title() => this.label;
}
SHARP;

$root = async_project('await-in-constructor', $source);
echo implode("\n", async_errors($root)), "\n";
$fixed = async_fix($root);
echo rtrim($fixed) === rtrim($source) ? "the fix changes nothing" : "the fix changed the file", "\n";
remove_project($root);
?>
--EXPECT--
`Page`'s constructor awaits `this.load`. A constructor can't wait: load the value in an `async static Page load(…)` and pass it to the constructor.
the fix changes nothing
