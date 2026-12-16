--TEST--
mago compile refuses an async lambda passed straight to one of the engine's own functions, which keeps the Async it gives
--FILE--
<?php
require __DIR__ . '/async.inc';

$source = <<<'SHARP'
namespace App;

import Sharp.Interop.Import;

class Page
{
    [Import("array_map")]
    private static List<string> mapped(Function<string(string)> callback, List<string> items);

    public List<string> bodies(List<string> urls) => Page.mapped(async (string url) => await this.label(url), urls);

    private async string label(string url) => url;
}
SHARP;

$root = async_project('an_async_lambda_given_to_an_engine_funct', $source);
echo implode("\n", async_errors($root)), "\n";
remove_project($root);
?>
--EXPECT--
`array_map` keeps what this lambda gives, an `Async` that never runs. Use `List.map` and await the calls with `Async.parallel`.
