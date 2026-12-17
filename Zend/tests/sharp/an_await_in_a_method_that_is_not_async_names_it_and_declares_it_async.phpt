--TEST--
mago compile refuses an await in a method that is not async, and --fix declares the method async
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

    public string dashboard(string id)
    {
        const response = await this.http.get("/users/" + id);
        return response.body.toText();
    }
}
SHARP;

$root = async_project('await-outside-async', $source);
echo implode("\n", async_errors($root)), "\n";
echo async_fix($root);
echo count(async_errors($root)), " errors after the fix\n";
remove_project($root);
?>
--EXPECT--
`dashboard` awaits on line 13, so it's async. Declare it `public async string dashboard(string id)`.
namespace App;

import Sharp.Net.Http;

class Page
{
    public Page(
        private Http http,
    ) {}

    public async string dashboard(string id)
    {
        const response = await this.http.get("/users/" + id);
        return response.body.toText();
    }
}
0 errors after the fix
