--TEST--
A RedisConnection call that Redis answers after 1 s returns its value with the default syncTimeout of 5 s, and throws 'Redis: timed out' before the answer when syncTimeout is 200 ms
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

use Sharp\Data\SystemRedisConnection;
use Sharp\Time\Duration;

$base = sys_get_temp_dir() . '/sharp-slow-redis-' . getmypid();
file_put_contents("$base.php", <<<'PHP'
<?php
$server = stream_socket_server("tcp://127.0.0.1:0");
echo stream_socket_get_name($server, false), "\n";
fflush(STDOUT);
$clients = [];
$buffers = [];
$due = [];
while (true) {
    $read = array_merge([$server], $clients);
    $write = $except = [];
    if (stream_select($read, $write, $except, 0, 20000) > 0) {
        foreach ($read as $stream) {
            if ($stream === $server) {
                $clients[] = stream_socket_accept($server);
                continue;
            }
            $key = array_search($stream, $clients, true);
            $data = fread($stream, 8192);
            if ($data === "" || $data === false) {
                fclose($stream);
                unset($clients[$key], $buffers[$key]);
                continue;
            }
            $buffers[$key] = ($buffers[$key] ?? "") . $data;
            while (preg_match("/^\*(\d+)\r\n/", $buffers[$key], $head)) {
                $rest = substr($buffers[$key], strlen($head[0]));
                $words = [];
                for ($i = 0; $i < (int) $head[1]; $i++) {
                    if (!preg_match("/^\\$(\d+)\r\n/", $rest, $size) || strlen($rest) < strlen($size[0]) + $size[1] + 2) {
                        break 2;
                    }
                    $words[] = substr($rest, strlen($size[0]), (int) $size[1]);
                    $rest = substr($rest, strlen($size[0]) + (int) $size[1] + 2);
                }
                $buffers[$key] = $rest;
                $slow = strtoupper($words[0] ?? "") === "GET";
                $due[] = [microtime(true) + ($slow ? 1.0 : 0.0), $key, $slow ? "$5\r\nvalue\r\n" : "+OK\r\n"];
            }
        }
    }
    foreach ($due as $index => [$at, $key, $reply]) {
        if ($at <= microtime(true) && isset($clients[$key])) {
            fwrite($clients[$key], $reply);
            unset($due[$index]);
        }
    }
}
PHP);

$server = proc_open([PHP_BINARY, "$base.php"], [1 => ['pipe', 'w']], $pipes);
$address = trim(fgets($pipes[1]));
$url = "redis://$address";

try {
    $patient = new SystemRedisConnection($url);
    echo 'default: ', $patient->command(['GET', 'k']), "\n";

    $impatient = new SystemRedisConnection($url, Duration::ofMilliseconds(200));
    $started = hrtime(true);
    try {
        $impatient->command(['GET', 'k']);
        echo "no throw\n";
    } catch (Throwable $e) {
        $waited = (hrtime(true) - $started) / 1e6;
        echo $e->getMessage() === 'Redis: timed out' ? 'timed out' : $e->getMessage(), "\n";
        echo $waited < 900 ? "gave up before the answer\n" : "waited {$waited} ms\n";
    }
} finally {
    proc_terminate($server);
    proc_close($server);
    unlink("$base.php");
}
?>
--EXPECT--
default: value
timed out
gave up before the answer
