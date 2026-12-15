--TEST--
A console command takes values by position: each parameter of its options type marked [Argument] binds the next token without `--`, an argument with a default or a null type is optional, a missing required argument or an extra token is refused, and --help lists the arguments before the options.
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('console-arguments', 'vendor', [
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

    public ExitCode main() =>
        new Commands(this.environment, this.console).add("design:add", "Adds a design.", this.add).run();

    private ExitCode add(AddDesign options)
    {
        this.console.writeLine(`${options.type} ${options.identifier ?? "null"} ${options.dryRun}`);

        return ExitCode.success;
    }
}
SHARP,
    'app/AddDesign.sharp' => <<<'SHARP'
namespace Demo;

import Sharp.System.Argument;

internal struct AddDesign
{
    internal AddDesign(
        [Argument]
        internal string type { get; },

        [Argument]
        internal string? identifier { get; } = null,

        internal bool dryRun { get; } = false,
    ) {}
}
SHARP,
]);

foreach ([
    'design:add page home --dry-run',
    'design:add page',
    'design:add',
    'design:add page home extra',
    'design:add --help',
] as $arguments) {
    $php = escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' ' . getenv('TEST_PHP_EXTRA_ARGS');
    exec('cd ' . escapeshellarg($root) . " && $php app/DesignCommands.sharp $arguments 2>stderr.txt", $output, $status);
    $errors = trim(file_get_contents("$root/stderr.txt"));
    echo "$arguments: exit $status\n";
    foreach ($output as $line) {
        echo "  stdout: $line\n";
    }
    foreach ($errors === '' ? [] : explode("\n", $errors) as $line) {
        echo "  stderr: $line\n";
    }
    $output = [];
}

remove_project($root);
?>
--EXPECT--
design:add page home --dry-run: exit 0
  stdout: page home true
design:add page: exit 0
  stdout: page null false
design:add: exit 1
  stderr: Required argument missing for command: 'design:add'.
  stderr: Run 'design:add --help' for its options.
design:add page home extra: exit 1
  stderr: Unrecognized argument 'extra'.
  stderr: Run 'design:add --help' for its options.
design:add --help: exit 0
  stdout: Adds a design.
  stdout:   <type>
  stdout:   [<identifier>]
  stdout:   --dry-run <bool> (default: false)
