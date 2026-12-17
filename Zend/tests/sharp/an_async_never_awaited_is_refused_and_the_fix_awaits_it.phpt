--TEST--
mago compile refuses an Async a statement drops and an Async a local holds and nothing reads, and --fix awaits each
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

    public async string fire(string id)
    {
        this.http.get(id);
        const response = this.http.get(id);
        return "done";
    }
}
SHARP;

$root = async_project('async-never-awaited', $source);
echo implode("\n", async_errors($root)), "\n";
echo async_fix($root);
echo count(async_errors($root)), " errors after the fix\n";
remove_project($root);
?>
--EXPECT--
`this.http.get(id)` is an Async<HttpResponse> that is never awaited, so it never runs. Write `await this.http.get(id)`.
`response` holds an Async<HttpResponse> that is never awaited, so it never runs. Write `const response = await this.http.get(id)`.
namespace App;

import Sharp.Net.Http;

class Page
{
    public Page(
        private Http http,
    ) {}

    public async string fire(string id)
    {
        await this.http.get(id);
        const response = await this.http.get(id);
        return "done";
    }
}
0 errors after the fix
