--TEST--
mago compile refuses an await in a lambda a plain PHP function calls, names the function, and its fix changes nothing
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

    public List<string> bodies(List<string> urls) => Page.mapped((string url) => await this.label(url), urls);

    private async string label(string url) => url;
}
SHARP;

$root = async_project('await-in-plain-php-lambda', $source);
echo implode("\n", async_errors($root)), "\n";
$fixed = async_fix($root);
echo rtrim($fixed) === rtrim($source) ? "the fix changes nothing" : "the fix changed the file", "\n";
remove_project($root);
?>
--EXPECT--
this lambda awaits, and `array_map` is plain PHP, which can't await it. Await the values before the call.
the fix changes nothing
