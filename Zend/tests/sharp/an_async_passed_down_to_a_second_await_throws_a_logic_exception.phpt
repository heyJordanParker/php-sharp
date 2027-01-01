--TEST--
An Async runs once: a second await the compiler can't see throws a LogicException, whether the first await ended or still runs
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('async-twice-at-run-time', 'vendor', [
    'app/Console/Probe.sharp' => <<<'SHARP'
namespace App.Console;

import Sharp.Async;
import Sharp.CommandLine.Console;
import Sharp.CommandLine.ExitCode;

public class Probe
{
    public Probe(private Console console) {}

    private async string name(string id) => id;

    private async string again(Async<string> later) => await later;

    private async string inside(Async<string> later) => await later;

    private async string reentrant(string id)
    {
        const first = this.name(id);
        const result = await this.inside(first);
        this.console.writeLine(`first ${result}`);

        return await this.again(first);
    }

    public async ExitCode main()
    {
        try {
            const result = await this.reentrant("x");
            this.console.writeLine(result);
        } catch (InvalidOperationException error) {
            this.console.writeLine(`InvalidOperationException: ${error.getMessage()}`);
        }

        return ExitCode.success;
    }
}

SHARP,
]);

run_program($root, 'app/Console/Probe.sharp');

remove_project($root);
?>
--EXPECT--
php app/Console/Probe.sharp
  first x
  InvalidOperationException: An Async runs once, and this one has run or is running.
exit 0
