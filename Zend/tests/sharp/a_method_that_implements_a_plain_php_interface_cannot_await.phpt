--TEST--
mago compile refuses an await in a method that implements an interface of plain PHP, names the method and the interface, and its fix changes nothing
--FILE--
<?php
require __DIR__ . '/async.inc';

$source = <<<'SHARP'
namespace App;

import Sharp.Net.Http;
import Stringable;

class Money : Stringable
{
    public Money(private Http http) {}

    public string __toString()
    {
        return (await this.http.get("/money")).body.toText();
    }
}
SHARP;

$root = async_project('await-in-plain-php-interface', $source);
echo implode("\n", async_errors($root)), "\n";
$fixed = async_fix($root);
echo rtrim($fixed) === rtrim($source) ? "the fix changes nothing" : "the fix changed the file", "\n";
remove_project($root);
?>
--EXPECT--
`Money.__toString` implements plain PHP's `Stringable`, which plain PHP calls without waiting, so it can't await. Await the value before.
the fix changes nothing
