--TEST--
mago compile refuses an await in a method that implements an interface of plain PHP, names the method and the interface, and its fix changes nothing
--FILE--
<?php
require __DIR__ . '/async.inc';

$source = <<<'SHARP'
namespace App;


class Page : Countable
{
    public int count()
    {
        return await this.load();
    }

    private async int load() => 7;
}
SHARP;

$root = async_project('await-in-plain-php-interface', $source);
echo implode("\n", async_errors($root)), "\n";
$fixed = async_fix($root);
echo rtrim($fixed) === rtrim($source) ? "the fix changes nothing" : "the fix changed the file", "\n";
remove_project($root);
?>
--EXPECT--
`Page.count` implements plain PHP's `Countable`, which plain PHP calls without waiting, so it can't await. Await the value before.
the fix changes nothing
