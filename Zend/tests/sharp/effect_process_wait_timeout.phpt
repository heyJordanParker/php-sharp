--TEST--
PHP# ChildProcess.wait takes a timeout, as Process.run does: past it, the program and every program it started are ended, wait throws RuntimeException, readError still gives what it wrote, and wait gives -1, and a program that exits within it gives its exit code
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

use Sharp\Time\Duration;

$process = new Sharp\CommandLine\SystemProcess();

$hung = $process->start('sh', ['-c', 'echo started >&2; sleep 100000']);
// The program leads a process group of its own, whose id is its pid.
$group = proc_get_status((fn () => $this->handle)->call($hung))['pid'];
try {
    Sharp\Internal\drive($hung->wait(Duration::ofSeconds(1)));
} catch (RuntimeException $e) {
    echo get_class($e), ': ', $e->getMessage(), "\n";
}
var_dump(Sharp\Internal\drive($hung->readError()), Sharp\Internal\drive($hung->wait()));
// No program of the group is left, the `sleep` that `sh` started included. A signalled program exits on its own
// schedule, so the test polls the group, with a ceiling of 2 seconds.
$left = true;
for ($polls = 0; $left && $polls < 200; $polls++) {
    $left = posix_kill(-$group, 0);
    if ($left) {
        usleep(10_000);
    }
}
var_dump($left);

$quick = $process->start('sh', ['-c', 'exit 3']);
var_dump(Sharp\Internal\drive($quick->wait()));
?>
--EXPECT--
Sharp\IOException: ChildProcess.wait: the program ran past its timeout
string(8) "started
"
int(-1)
bool(false)
int(3)
