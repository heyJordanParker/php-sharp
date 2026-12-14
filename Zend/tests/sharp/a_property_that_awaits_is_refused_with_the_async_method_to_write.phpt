--TEST--
mago compile refuses an await in a property's get, names the property, and its fix changes nothing
--FILE--
<?php
require __DIR__ . '/async.inc';

$source = <<<'SHARP'
namespace App;

import Sharp.Net.Http;

class Order
{
    public Order(private Http http) {}

    public string total => (await this.http.get("/total")).body.toText();
}
SHARP;

$root = async_project('await-in-property', $source);
echo implode("\n", async_errors($root)), "\n";
$fixed = async_fix($root);
echo rtrim($fixed) === rtrim($source) ? "the fix changes nothing" : "the fix changed the file", "\n";
remove_project($root);
?>
--EXPECT--
`Order.total` awaits in its `get`. A property can't wait: make it the async method `total()`.
the fix changes nothing
