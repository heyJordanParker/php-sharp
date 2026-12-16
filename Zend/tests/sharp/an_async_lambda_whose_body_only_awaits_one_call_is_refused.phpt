--TEST--
mago compile refuses an async lambda whose body only awaits one call, and names the plain lambda to write
--FILE--
<?php
require __DIR__ . '/async.inc';

$source = <<<'SHARP'
namespace App;

public class Page
{
    public async List<int> sizes(List<int> ids) => await Async.parallel(...ids.map(async (int id) => await this.size(id)));

    private async int size(int id) => id;
}
SHARP;

$root = async_project('an_async_lambda_whose_body_only_awaits_o', $source);
echo implode("\n", async_errors($root)), "\n";
remove_project($root);
?>
--EXPECT--
This lambda only awaits `this.size(id)`. Write `(int id) => this.size(id)`.
