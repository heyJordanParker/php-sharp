--TEST--
Process.exit in a call Async.parallel started ends the program at once with its code, as an exit from main does, and no other call gets the exit as an exception
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('process-exit-in-a-parallel-call', 'vendor', [
    'app/Console/Quits.sharp' => <<<'SHARP'
namespace App.Console;

import Sharp.CommandLine.Console;
import Sharp.CommandLine.ExitCode;
import Sharp.CommandLine.Process;

public class Quits
{
    public Quits(private Console console, private Process process) { }

    public async void main()
    {
        await Async.parallel(this.quit(), this.count());
        this.console.writeLine("after the calls");
    }

    private async void quit()
    {
        this.console.writeLine("quitting");
        this.process.exit(new ExitCode(3));
    }

    private async void count()
    {
        this.console.writeLine("counting");
    }
}

SHARP,
]);

$php = escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' ' . getenv('TEST_PHP_EXTRA_ARGS');
exec('cd ' . escapeshellarg($root) . " && $php app/Console/Quits.sharp 2>&1", $output, $status);
echo "php app/Console/Quits.sharp: exit $status\n";
foreach (array_filter($output) as $line) {
    echo "  $line\n";
}

remove_project($root);
?>
--EXPECT--
php app/Console/Quits.sharp: exit 3
  quitting
