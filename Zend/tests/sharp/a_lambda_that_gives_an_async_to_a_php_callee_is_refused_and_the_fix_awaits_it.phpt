--TEST--
mago compile refuses a lambda that isn't async and gives an Async to a callee of a .php file, which keeps it, and the fix writes `async` and the `await`
--FILE--
<?php
require __DIR__ . '/async.inc';

$source = <<<'SHARP'
namespace App;

extern Runner uses none;

public class Page
{
    public int sent(Runner runner) => runner.run(() => this.send());

    private async int send() => 1;
}
SHARP;

$root = async_project('a_lambda_that_gives_an_async_to_a_php_ca', $source, ['app/Runner.php' => "<?php\n\nnamespace App;\n\nclass Runner\n{\n    public function run(callable \$callback): int\n    {\n        \$kept = \$callback();\n        assert(is_int(\$kept));\n\n        return \$kept;\n    }\n}\n"]);
echo implode("\n", async_errors($root)), "\n";
$fixed = async_fix($root);
echo str_contains($fixed, 'runner.run(async () => await this.send())') ? "the fix writes it" : $fixed, "\n";
echo implode("\n", async_errors($root)), "--\n";
remove_project($root);
?>
--EXPECT--
`Runner::run` runs this lambda and keeps what it gives, an `Async` nothing awaits. Write `async` before it and `await` the call.
the fix writes it
--
