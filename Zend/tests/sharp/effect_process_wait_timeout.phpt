--TEST--
PHP# ChildProcess.wait takes a timeout, as Process.run does: past it, the program and every program it started are ended, wait throws RuntimeException, readError still gives what it wrote, and wait gives -1, and a program that exits within it gives its exit code
--FILE--
<?php
require __DIR__ . '/effect_classes.inc';

use Sharp\Time\Duration;

$process = new Sharp\System\SystemProcess();

$hung = $process->start('sh', ['-c', 'echo started >&2; sleep 100000']);
// The program leads a process group of its own, whose id is its pid.
$group = proc_get_status((fn () => $this->handle)->call($hung))['pid'];
try {
    $hung->wait(Duration::ofSeconds(1));
} catch (RuntimeException $e) {
    echo get_class($e), ': ', $e->getMessage(), "\n";
}
var_dump($hung->readError(), $hung->wait());
// No program of the group is left, the `sleep` that `sh` started included.
var_dump(posix_kill(-$group, 0));

$quick = $process->start('sh', ['-c', 'exit 3']);
var_dump($quick->wait());
?>
--EXPECT--
RuntimeException: ChildProcess.wait: the program ran past its timeout
string(8) "started
"
int(-1)
bool(false)
int(3)
