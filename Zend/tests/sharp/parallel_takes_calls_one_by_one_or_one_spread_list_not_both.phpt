--TEST--
mago compile refuses Async.parallel calls written one by one beside a spread list
--FILE--
<?php
require __DIR__ . '/async.inc';

$source = <<<'SHARP'
namespace App;

public class Page
{
    public async void run(List<Async<int>> more)
    {
        await Async.parallel(this.one(), ...more);
    }

    private async int one() => 1;
}
SHARP;

$root = async_project('parallel-takes-calls-one-by-one-or-one-s', $source);
echo implode("\n", async_errors($root)), "\n";
remove_project($root);
?>
--EXPECT--
`Async.parallel` takes calls written one by one, or one spread list, not both. Write the list's calls into the same list, or await them in a second `Async.parallel`.
