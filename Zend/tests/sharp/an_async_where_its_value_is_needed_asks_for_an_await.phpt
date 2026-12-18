--TEST--
mago compile names the missing await where an Async stands where its value is needed, and --fix writes it
--FILE--
<?php
require __DIR__ . '/async.inc';

$source = <<<'SHARP'
namespace App;

import Sharp.Net.Http;
import Sharp.Net.HttpResponse;

class Page
{
    public Page(
        private Http http,
    ) {}

    private string show(HttpResponse response) => response.body.toText();

    public async string member(string id)
    {
        return this.http.get(id).body.toText();
    }

    public async string argument(string id)
    {
        return this.show(this.http.get(id));
    }

    public async HttpResponse giveBack(string id)
    {
        return this.http.get(id);
    }

    public async string assigned(string id)
    {
        HttpResponse response = this.http.get(id);
        return this.show(response);
    }
}
SHARP;

$root = async_project('async-needs-await', $source);
echo implode("\n", async_errors($root)), "\n";
echo async_fix($root);
echo count(async_errors($root)), " errors after the fix\n";
remove_project($root);
?>
--EXPECT--
`this.http.get(id)` gives an Async<HttpResponse>, and `.body` needs the HttpResponse. Write `await this.http.get(id)`.
`this.http.get(id)` gives an Async<HttpResponse>, and this argument needs the HttpResponse. Write `await this.http.get(id)`.
`this.http.get(id)` gives an Async<HttpResponse>, and this `return` needs the HttpResponse. Write `await this.http.get(id)`.
`this.http.get(id)` gives an Async<HttpResponse>, and this assignment needs the HttpResponse. Write `await this.http.get(id)`.
namespace App;

import Sharp.Net.Http;
import Sharp.Net.HttpResponse;

class Page
{
    public Page(
        private Http http,
    ) {}

    private string show(HttpResponse response) => response.body.toText();

    public async string member(string id)
    {
        return (await this.http.get(id)).body.toText();
    }

    public async string argument(string id)
    {
        return this.show(await this.http.get(id));
    }

    public async HttpResponse giveBack(string id)
    {
        return await this.http.get(id);
    }

    public async string assigned(string id)
    {
        HttpResponse response = await this.http.get(id);
        return this.show(response);
    }
}
0 errors after the fix
