--TEST--
A program blocked in Process.waitForSignal sleeps on the I/O thread's tokio::signal, so through 9 seconds of the wait nothing wakes it, it uses under 50 ms of CPU and writes nothing, and the signal still wakes it
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('a-program-blocked-in-wait-for-signal', 'vendor', [
    'app/Console/Blocked.sharp' => <<<'SHARP'
namespace App.Console;

import Sharp.CommandLine.Console;
import Sharp.CommandLine.ExitCode;
import Sharp.CommandLine.PosixSignal;
import Sharp.CommandLine.Process;

public class Blocked
{
    public Blocked(private Console console, private Process process) { }

    public async ExitCode main()
    {
        this.console.writeLine("waiting");
        await this.process.waitForSignal(PosixSignal.SIGTERM);
        this.console.writeLine("woken");

        return ExitCode.success;
    }
}

SHARP,
]);

// The CPU seconds the process `pid` used so far: utime and stime of /proc/<pid>/stat on Linux, in clock ticks, and
// ps's cputime on macOS, which has no /proc.
function cpu_seconds(int $pid): float
{
    if (is_readable("/proc/$pid/stat")) {
        $stat = file_get_contents("/proc/$pid/stat");
        $fields = explode(' ', substr($stat, strrpos($stat, ')') + 2));

        return ($fields[11] + $fields[12]) / 100;
    }
    [$minutes, $seconds] = explode(':', trim(shell_exec("ps -o cputime= -p $pid")));

    return $minutes * 60 + (float) $seconds;
}

// How often the process `pid` left a CPU so far: the main thread's voluntary switches on Linux, and on macOS, which has
// no /proc, the process's context switches as top counts them. A thread that sleeps until its answer adds none.
function wakes(int $pid): int
{
    if (is_readable("/proc/$pid/status")) {
        preg_match('/^voluntary_ctxt_switches:\s+(\d+)/m', file_get_contents("/proc/$pid/status"), $found);

        return (int) $found[1];
    }

    return (int) preg_replace('/.*^CSW\s+(\d+).*/ms', '$1', shell_exec("top -l 1 -pid $pid -stats csw"));
}

// Whether the program writes anything within `seconds`, which a program blocked in its wait never does.
function writes_within($stream, int $seconds): bool
{
    $read = [$stream];
    $none = [];

    return stream_select($read, $none, $none, $seconds) > 0;
}

$php = escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' ' . getenv('TEST_PHP_EXTRA_ARGS');
// exec gives the shell's process to the program, so its pid is the program's.
$process = proc_open("exec $php app/Console/Blocked.sharp", [['pipe', 'r'], ['pipe', 'w'], ['redirect', 1]], $pipes, $root);
$pid = proc_get_status($process)['pid'];
echo trim(fgets($pipes[1])), "\n";
writes_within($pipes[1], 1);
$before = cpu_seconds($pid);
$woken = wakes($pid);
echo writes_within($pipes[1], 9) ? "wrote while it waited\n" : "wrote nothing for 9 seconds\n";
$used = cpu_seconds($pid) - $before;
$woken = wakes($pid) - $woken;
echo $woken < 20 ? "slept through it\n" : "woke $woken times\n";
echo $used < 0.05 ? "under 50 ms of CPU\n" : "used $used s of CPU\n";
posix_kill($pid, SIGTERM);
echo trim(stream_get_contents($pipes[1])), "\n";
echo 'exit ', proc_close($process), "\n";

remove_project($root);
?>
--EXPECT--
waiting
wrote nothing for 9 seconds
slept through it
under 50 ms of CPU
woken
exit 0
