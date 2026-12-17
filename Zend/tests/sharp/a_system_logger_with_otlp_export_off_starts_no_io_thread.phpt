--TEST--
A SystemLogger with OTLP export off writes its records and starts no sharp-io thread, while one with export on starts the engine's I/O thread that sends them
--SKIPIF--
<?php
if (PHP_OS_FAMILY !== 'Linux') die('skip it counts the threads /proc/self/task names');
?>
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

use Sharp\Logging\LogLevel;
use Sharp\Logging\OtlpExport;
use Sharp\Logging\SystemLogger;

function io_threads(): int
{
    $count = 0;
    foreach (glob('/proc/self/task/*/comm') as $comm) {
        $count += trim(file_get_contents($comm)) === 'sharp-io' ? 1 : 0;
    }
    return $count;
}

// A run of the suite that runs each test twice in one process finds the I/O thread the first run started.
$before = io_threads();
(new SystemLogger(LogLevel::Information))->error('export off');
echo 'export off starts no I/O thread: ', var_export(io_threads() === $before, true), "\n";
(new SystemLogger(LogLevel::Information, new OtlpExport('http://127.0.0.1:9/v1/logs', [], 'shop')))->error('export on');
echo 'export on runs one I/O thread: ', var_export(io_threads() === 1, true), "\n";
?>
--EXPECTF--
%Aexport off starts no I/O thread: true
%Aexport on runs one I/O thread: true
%A
