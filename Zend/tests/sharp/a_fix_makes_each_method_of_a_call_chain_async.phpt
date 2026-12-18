--TEST--
mago fix makes every method of a chain of calls to an Http call async, and awaits each
--FILE--
<?php
require __DIR__ . '/async.inc';

$source = <<<'SHARP'
namespace App;

import Sharp.Net.Http;

class Page
{
    public Page(
        private Http http,
    ) {}

    public string outer(string id)
    {
        return this.middle(id);
    }

    public string middle(string id)
    {
        return this.inner(id);
    }

    public string inner(string id)
    {
        return this.http.get(id).body.toText();
    }
}
SHARP;

$root = async_project('async-chain', $source);
echo implode("\n", async_errors($root)), "\n";
echo async_fix_stable($root);
echo count(async_errors($root)), " errors after the fix\n";
remove_project($root);
?>
--EXPECT--
`inner` isn't async, so it can't await `get`. Declare `inner` async.
namespace App;

import Sharp.Net.Http;

class Page
{
    public Page(
        private Http http,
    ) {}

    public async string outer(string id)
    {
        return await this.middle(id);
    }

    public async string middle(string id)
    {
        return await this.inner(id);
    }

    public async string inner(string id)
    {
        return (await this.http.get(id)).body.toText();
    }
}
0 errors after the fix
