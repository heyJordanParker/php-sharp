--TEST--
A process that loads a file a compile is compiling waits for that compile and runs what it published, and with no compile running the file is still refused as out of date
--FILE--
<?php
require __DIR__ . '/program.inc';

const GREETING = "namespace App;\n\nclass Greeting\n{\n    internal static string text() => \"one\";\n}\n";

$root = program_project('stale-waits', 'vendor', [
    'app/Greeting.sharp' => GREETING,
    'app/Run.sharp' => <<<'SHARP'
namespace App;

import Sharp.CommandLine.Console;

public class Run
{
    private Console console;

    public Run(Console console)
    {
        this.console = console;
    }

    public async void main()
    {
        this.console.writeLine("started");
        await this.console.readLine();
        this.console.writeLine(Greeting.text());
    }
}

SHARP,
]);
file_put_contents("$root/app/Greeting.sharp", str_replace('"one"', '"two"', GREETING));

// The process reads the generation that holds the old Greeting.sharp as it loads Run.sharp, then waits on its input.
$process = proc_open([getenv('TEST_PHP_EXECUTABLE'), '-n', 'app/Run.sharp'], [['pipe', 'r'], ['pipe', 'w'], ['redirect', 1]],
    $pipes, $root);
echo fgets($pipes[1]);

// A compile publishes the edit, and the process loads Greeting.sharp while a run holds its file in .sharp/runs/live.
run_mago($root);
$run = fopen("$root/.sharp/runs/live/held", 'w');
flock($run, LOCK_SH);
fwrite($pipes[0], "\n");
fclose($pipes[0]);
flock($run, LOCK_UN);
fclose($run);
echo stream_get_contents($pipes[1]);
echo 'exit ', proc_close($process), "\n";

// With no compile running, an edit that no compile published is refused.
file_put_contents("$root/app/Greeting.sharp", str_replace('"one"', '"three"', GREETING));
run_program($root, 'app/Run.sharp < /dev/null');
remove_project($root);
?>
--EXPECTF--
started
two
exit 0
php app/Run.sharp < /dev/null
  started
%A  error: CompileError: app/Greeting.sharp is out of date (app/Greeting.sharp changed). Run sharp build.
    at app/Run.sharp:18
exit 101
