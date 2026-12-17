--TEST--
A SystemLogger with OTLP export off writes its records and starts no sharp-io thread, while one with export on sends each record to the OTLP endpoint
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

// The collector: it takes the one OTLP request the I/O thread sends, and answers 200.
$collector = stream_socket_server('tcp://127.0.0.1:0');
$endpoint = 'http://' . stream_socket_get_name($collector, false) . '/v1/logs';
(new SystemLogger(LogLevel::Information, new OtlpExport($endpoint, [], 'shop')))->error('export on');
$request = stream_socket_accept($collector, 30);
$head = '';
while (($line = fgets($request)) !== "\r\n") {
    $head .= $line;
}
preg_match('/^content-length: *(\d+)/mi', $head, $length);
$body = '';
while (strlen($body) < (int) $length[1]) {
    $body .= fread($request, (int) $length[1] - strlen($body));
}
fwrite($request, "HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
echo strtok($head, "\r\n"), "\n";
echo 'export on sends the record: ', var_export(str_contains($body, 'export on'), true), "\n";
?>
--EXPECTF--
%Aexport off starts no I/O thread: true
%APOST /v1/logs HTTP/1.1
export on sends the record: true
