--TEST--
A console program asks Console whether its output is redirected, true into a pipe and false on a terminal, as .NET's Console.IsOutputRedirected
--FILE--
<?php
require __DIR__ . '/program.inc';

$program = static fn (string $name, string $body) => <<<SHARP
namespace App.Console;

import Sharp.CommandLine.Console;

public class $name
{
    public $name(private Console console) { }

    public void main()
    {
$body
    }
}

SHARP;

$root = program_project('a-console-program-reads-redirection', 'vendor', [
    'app/Console/Redirected.sharp' => $program(
        'Redirected',
        '        this.console.writeLine(this.console.isOutputRedirected() ? "redirected" : "terminal");',
    ),
]);

$php = escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' ' . getenv('TEST_PHP_EXTRA_ARGS');
exec('cd ' . escapeshellarg($root) . " && $php app/Console/Redirected.sharp | cat", $output, $status);
echo "piped: exit $status\n  ", implode("\n  ", $output), "\n";

// A pseudo-terminal of its own for standard output, as a terminal window gives a program.
$process = proc_open("$php app/Console/Redirected.sharp", [['pipe', 'r'], ['pty'], ['pipe', 'w']], $pipes, $root);
fclose($pipes[0]);
$written = '';
while (($read = @fread($pipes[1], 8192)) !== false && $read !== '') {
    $written .= $read;
}
echo 'on a terminal: exit ', proc_close($process), "\n  ", trim($written), "\n";

remove_project($root);
?>
--EXPECT--
piped: exit 0
  redirected
on a terminal: exit 0
  terminal
