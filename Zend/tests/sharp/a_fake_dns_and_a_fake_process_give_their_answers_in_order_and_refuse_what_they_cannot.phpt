--TEST--
A FakeDns and a FakeProcess give their answers in call order, and refuse a call with none left, an exit, a start and another signal
--FILE--
<?php
require __DIR__ . '/Container.inc';

use function Sharp\Internal\drive;

$root = container_project('fake-dns-process');
function refused(Closure $call): void
{
    try {
        $call();
    } catch (Sharp\InvalidOperationException $refused) {
        echo $refused->getMessage(), "\n";
    }
}
$dns = new Sharp\Testing\FakeDns([[]]);
echo count(drive($dns->addresses('a.test'))), "\n";
refused(fn () => drive($dns->addresses('b.test')));
echo json_encode($dns->asked), "\n";
$process = new Sharp\Testing\FakeProcess([new Sharp\System\ProcessResult(0, 'out', '')], [Sharp\System\PosixSignal::SIGTERM]);
echo drive($process->run('ls', ['-l']))->output, "\n";
refused(fn () => drive($process->run('ls')));
refused(fn () => $process->exit(new Sharp\System\ExitCode(1)));
refused(fn () => $process->start('cat'));
refused(fn () => drive($process->waitForSignal(Sharp\System\PosixSignal::SIGINT)));
drive($process->waitForSignal(Sharp\System\PosixSignal::SIGTERM));
echo json_encode([$process->ran, $process->exited]), "\n";
remove_project($root);
?>
--EXPECT--
0
FakeDns.addresses: no answer is left for "b.test"
["a.test"]
out
FakeProcess.run: no result is left for ls
FakeProcess.exit: the run exited with code 1
FakeProcess.start: cat needs a real process, so a test runs it through SystemProcess
FakeProcess.waitForSignal: no such signal is left to deliver
[[["ls","-l"]],[1]]
