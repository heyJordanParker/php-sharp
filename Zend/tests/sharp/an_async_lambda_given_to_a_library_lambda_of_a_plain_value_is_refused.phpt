--TEST--
mago compile refuses an async lambda passed where a PHP# library member takes a lambda that gives a plain value
--FILE--
<?php
require __DIR__ . '/async.inc';

$source = <<<'SHARP'
namespace App;

public class Page
{
    public async List<int> kept(List<int> ids) => ids.filter(async (int id) => await this.valid(id));

    private async bool valid(int id) => id > 0;
}
SHARP;

$root = async_project('an_async_lambda_given_to_a_library_lambd', $source);
echo implode("\n", async_errors($root)), "\n";
remove_project($root);
?>
--EXPECT--
`List.filter` takes a lambda that gives `bool`, so it can't wait. Await the values first, then filter them.
