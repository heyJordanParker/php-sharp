--TEST--
mago compile refuses an Async awaited twice where it sees both awaits
--FILE--
<?php
require __DIR__ . '/async.inc';

$source = <<<'SHARP'
namespace App;

import Sharp.Net.Http;

class Page
{
    public Page(private Http http) {}

    public async string twice(string id)
    {
        const later = this.http.get(id);
        const first = await later;
        const second = await later;
        return first.body.toText() + second.body.toText();
    }
}
SHARP;

$root = async_project('await-twice', $source);
echo implode("\n", async_errors($root)), "\n";
remove_project($root);
?>
--EXPECT--
`later` is awaited on line 12 and again on line 13, and an Async runs once. Keep the first result in a const and read the const.
