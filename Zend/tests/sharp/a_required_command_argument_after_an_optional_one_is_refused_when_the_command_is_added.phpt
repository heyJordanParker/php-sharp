--TEST--
An options type whose required [Argument] follows an optional one throws ValueError when the command is added.
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('console-argument-order', 'vendor', [
    'composer.json' => '{"type": "project", "autoload": {"psr-4": {"Demo\\\\": "app/", "App\\\\Console\\\\": "app/Console/"}}}' . "\n",
    'mago.toml' => "[source]\npaths = [\"app\"]\nincludes = [\"vendor\"]\n",
    'app/DesignCommands.sharp' => <<<'SHARP'
namespace Demo;

import Sharp.IO.Console;
import Sharp.System.Commands;
import Sharp.System.Environment;
import Sharp.System.ExitCode;

public class DesignCommands
{
    public DesignCommands(
        private Environment environment,
        private Console console,
    ) {}

    public ExitCode main()
    {
        try {
            return new Commands(this.environment, this.console).add("design:add", "Adds a design.", this.add).run();
        } catch (Throwable failure) {
            this.console.writeLine(failure.getMessage());

            return ExitCode.failure;
        }
    }

    private ExitCode add(AddDesign options) => ExitCode.success;
}
SHARP,
    'app/AddDesign.sharp' => <<<'SHARP'
namespace Demo;

import Sharp.System.Argument;

internal struct AddDesign
{
    internal AddDesign(
        [Argument]
        internal string? identifier { get; },

        [Argument]
        internal string type { get; },
    ) {}
}
SHARP,
]);

run_program($root, 'app/DesignCommands.sharp design:add page');
remove_project($root);
?>
--EXPECT--
php app/DesignCommands.sharp design:add page
  `AddDesign.type` is required, so it comes before the optional `AddDesign.identifier`.
exit 1
