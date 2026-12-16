--TEST--
mago compile refuses a method that checks an object, awaits and then changes the same object
--FILE--
<?php
require __DIR__ . '/async.inc';

$source = <<<'SHARP'
namespace App;

import Sharp.Net.Http;

class Page
{
    public Page(private Index index, private Http http) {}

    public async void sync(string x)
    {
        if (this.index.has(x)) {
            return;
        }
        await this.http.get(x);
        this.index.put(x);
    }
}
SHARP;

$more = [
    'app/Index.sharp' => <<<'SHARP'
namespace App;

public synchronized final class Index
{
    private int count = 0;

    public bool has(string key) => this.count > 0;

    public void put(string key)
    {
        this.count = this.count + 1;
    }
}
SHARP,
];

$root = async_project('a-check-and-a-change-of-one-object-acros', $source, $more);
echo implode("\n", async_errors($root)), "\n";
remove_project($root);
?>
--EXPECT--
`sync` checks `this.index.has(x)` on line 11 and changes `this.index` with `put` on line 15, after an `await`. Another call can change it in between. Move the check and the change into one method of a synchronized `Index`.
