--TEST--
A delegate of a method returning Box<Domain> is refused by Function<Box<Any?>(...)>, since a type parameter with no marker takes no substitution, spec section 11.1, and the ArgumentException names both types
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('delegate-box-any-result', 'vendor', [
    'app/Domain.sharp' => <<<'SHARP'
namespace App;

internal class Domain
{
    internal Domain(internal string name { get; }) { }
}

SHARP,
    'app/Box.sharp' => <<<'SHARP'
namespace App;

internal class Box<T>
{
    internal Box(internal T value { get; set; }) { }
}

SHARP,
    'app/Service.sharp' => <<<'SHARP'
namespace App;

import Sharp.CommandLine.Console;

public class Service
{
    public Service(private Console console) { }

    public void main()
    {
        const boxed = typeof(Service).method("boxed") ?? throw new InvalidOperationException("no boxed");
        try {
            boxed.createDelegate<Function<Box<Any?>(Service)>>();
        } catch (ArgumentException refused) {
            this.console.writeLine(refused.getMessage());
        }
    }

    internal Box<Domain> boxed() => new Box<Domain>(new Domain("example.org"));
}

SHARP,
]);

$php = escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' ' . getenv('TEST_PHP_EXTRA_ARGS');
exec('cd ' . escapeshellarg($root) . " && $php app/Service.sharp 2>&1", $output, $status);
echo implode("\n", $output), "\n";

remove_project($root);
?>
--EXPECT--
`App.Service.boxed` returns `App.Box<App.Domain>`, and `Function<App.Box<Any?>(App.Service)>` returns `App.Box<Any?>`.
