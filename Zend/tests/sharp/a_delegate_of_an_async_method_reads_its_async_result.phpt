--TEST--
A delegate of an async method reads its result as its Async: a function type whose result is Any? takes no Async and the ArgumentException names the type to write, and the one that names its Async gives the int once awaited
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('delegate-async-result', 'vendor', [
    'app/Commands.sharp' => <<<'SHARP'
namespace App;

import Sharp.CommandLine.Console;

public class Commands
{
    public Commands(private Console console) { }

    public async void main()
    {
        const counted = typeof(Commands).method("counted") ?? throw new InvalidOperationException("no counted");
        try {
            counted.createDelegate<Function<Any?(Commands)>>();
        } catch (ArgumentException refused) {
            this.console.writeLine(refused.getMessage());
        }
        int n = await counted.createDelegate<Function<Async<int>(Commands)>>()(this);
        this.console.writeLine(`counted ${n}`);
    }

    internal async int counted() => 3;
}

SHARP,
]);

$php = escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' ' . getenv('TEST_PHP_EXTRA_ARGS');
exec('cd ' . escapeshellarg($root) . " && $php app/Commands.sharp 2>&1", $output, $status);
echo implode("\n", $output), "\n";

remove_project($root);
?>
--EXPECT--
`App.Commands.counted` returns `Sharp.Async<int>`, and `Function<Any?(App.Commands)>` takes no Async. Write `Function<Async<int>(App.Commands)>`.
counted 3
