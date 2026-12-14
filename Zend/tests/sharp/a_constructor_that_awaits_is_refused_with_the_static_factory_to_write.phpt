--TEST--
mago compile refuses an await in a constructor, names the awaited call, and its fix changes nothing
--FILE--
<?php
require __DIR__ . '/async.inc';

$source = <<<'SHARP'
namespace App;

import Sharp.Net.Http;

class Order
{
    private string label;

    public Order(private Http http)
    {
        const response = await this.http.get("/order");
        this.label = response.body.toText();
    }
}
SHARP;

$root = async_project('await-in-constructor', $source);
echo implode("\n", async_errors($root)), "\n";
$fixed = async_fix($root);
echo rtrim($fixed) === rtrim($source) ? "the fix changes nothing" : "the fix changed the file", "\n";
remove_project($root);
?>
--EXPECT--
`Order`'s constructor awaits `this.http.get`. A constructor can't wait: load the value in an `async static Order load(…)` and pass it to the constructor.
the fix changes nothing
