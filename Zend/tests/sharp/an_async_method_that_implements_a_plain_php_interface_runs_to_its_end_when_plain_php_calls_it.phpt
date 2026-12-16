--TEST--
A method that implements a plain PHP interface and awaits is refused until it is async, the fix declares it async, and
plain PHP's call of it runs it to its end and gets its result
--FILE--
<?php
require __DIR__ . '/async.inc';

$source = <<<'SHARP'
namespace App;

public class Page : Countable
{
    public int count()
    {
        return await this.load();
    }

    private async int load() => 7;
}
SHARP;

$root = async_project('await-in-plain-php-interface', $source, ['app/call.php' => <<<'PHP'
<?php
require __DIR__ . '/../vendor/autoload.php';

var_dump(count(new App\Page()));

PHP]);
echo implode("\n", async_errors($root)), "\n";
$fixed = async_fix($root);
echo str_contains($fixed, 'public async int count()') ? "the fix declares it async" : $fixed, "\n";
echo implode("\n", async_errors($root)), "--\n";
run_program($root, 'app/call.php');
remove_project($root);
?>
--EXPECT--
`Page.count` awaits, so it is async. Declare it `public async int count(…)`.
the fix declares it async
--
php app/call.php
  int(7)
exit 0
