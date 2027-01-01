--TEST--
A program awaits Process.waitForSignal in a task of its own, as Rust's tokio::signal waits, so a SIGTERM it gets completes the wait, the task cleans up with its own effects and exits 0, and a program that never waits ends with the signal's own exit
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('a-program-waits-for-a-signal', 'vendor', [
    'app/Console/Waits.sharp' => <<<'SHARP'
namespace App.Console;

import Sharp.CommandLine.Console;
import Sharp.CommandLine.ExitCode;
import Sharp.CommandLine.PosixSignal;
import Sharp.CommandLine.Process;

public class Waits
{
    public Waits(private Console console, private Process process) { }

    public async void main()
    {
        await Async.parallel(this.stop(), this.send());
    }

    private async void stop()
    {
        await this.process.waitForSignal(PosixSignal.SIGTERM);
        this.console.writeLine("got SIGTERM, cleaning up");
        this.process.exit(ExitCode.success);
    }

    private async void send()
    {
        await this.process.run("kill", ["-TERM", `${this.process.id()}`]);
    }
}

SHARP,
    'app/Console/Ignores.sharp' => <<<'SHARP'
namespace App.Console;

import Sharp.CommandLine.Console;
import Sharp.CommandLine.Process;

public class Ignores
{
    public Ignores(private Console console, private Process process) { }

    public async void main()
    {
        await this.process.run("kill", ["-TERM", `${this.process.id()}`]);
        this.console.writeLine("still running");
    }
}

SHARP,
]);

$php = escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' ' . getenv('TEST_PHP_EXTRA_ARGS');
foreach (['app/Console/Waits.sharp', 'app/Console/Ignores.sharp'] as $program) {
    // exec gives the shell's process to the program, so the signal that ends it ends the process proc_open watches.
    $process = proc_open("exec $php $program", [['pipe', 'r'], ['pipe', 'w'], ['redirect', 1]], $pipes, $root);
    fclose($pipes[0]);
    $output = stream_get_contents($pipes[1]);
    fclose($pipes[1]);
    // The status of a process a signal ended is the signal, which proc_get_status gives once it has ended. Its output
    // closed, so it ends within the 5 seconds the poll allows.
    for ($polls = 0; ($status = proc_get_status($process))['running'] && $polls < 500; $polls++) {
        usleep(10_000);
    }
    proc_close($process);
    echo "php $program: ", $status['signaled'] ? "ended by signal {$status['termsig']}" : "exit {$status['exitcode']}", "\n";
    foreach (array_filter(explode("\n", $output)) as $line) {
        echo "  $line\n";
    }
}

remove_project($root);
?>
--EXPECT--
php app/Console/Waits.sharp: exit 0
  got SIGTERM, cleaning up
php app/Console/Ignores.sharp: ended by signal 15
