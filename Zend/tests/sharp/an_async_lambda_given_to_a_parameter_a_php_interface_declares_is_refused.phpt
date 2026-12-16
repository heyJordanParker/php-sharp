--TEST--
mago compile refuses an async lambda passed to a project method whose parameter comes from an interface of a .php file, which keeps it
--FILE--
<?php
require __DIR__ . '/async.inc';

$source = <<<'SHARP'
namespace App;

public class Page : Rule
{
    public bool each(Function<bool(int)> check) => check(1);

    public async bool run() => this.each(async (int id) => await this.valid(id));

    private async bool valid(int id) => id > 0;
}
SHARP;

$root = async_project('an_async_lambda_given_to_a_parameter_a_p', $source, ['app/Rule.php' => "<?php\n\nnamespace App;\n\ninterface Rule\n{\n    /** @param \\Closure(int): bool \$check */\n    public function each(\\Closure \$check): bool;\n}\n"]);
echo implode("\n", async_errors($root)), "\n";
remove_project($root);
?>
--EXPECT--
`Page.each` takes a lambda that gives `bool`, and its parameter comes from `Rule.each`, which the project doesn't declare, so it can't wait. Move the awaits into an `async` method and pass its call.
