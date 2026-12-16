--TEST--
mago compile refuses a method that changes its object's field after an await in a class that is not synchronized
--FILE--
<?php
require __DIR__ . '/async.inc';

$source = <<<'SHARP'
namespace App;

import Sharp.Net.Http;

class Page
{
    private Map<string, string> pages = [:];

    public Page(private Http http) {}

    public async string fetchOnce(string url)
    {
        const response = await this.http.get(url);
        this.pages[url] = response.body.toText();

        return this.pages[url] ?? "";
    }
}
SHARP;

$root = async_project('a-change-after-an-await-in-a-class-that-', $source);
echo implode("\n", async_errors($root)), "\n";
remove_project($root);
?>
--EXPECT--
`fetchOnce` changes `this.pages` after an `await` on line 13, so another call can run in between. Declare `Page` synchronized.
