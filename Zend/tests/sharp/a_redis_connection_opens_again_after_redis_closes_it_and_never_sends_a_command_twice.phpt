--TEST--
A RedisConnection opens a new connection for the command after Redis closed the last one, waits out a refused or loading Redis until syncTimeout, and never sends again a command Redis already read
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

use Sharp\Data\RedisConnection;
use Sharp\Data\SystemRedisConnection;
use Sharp\Time\Duration;

// A server that speaks RESP and counts each command by name. `CLOSE`, `REFUSE`, `LOADING` and `DOWN` answer, close
// the connection and print `closed`, and `INCRBY` closes it with no answer. `SEEN name` answers the count of `name`.
$base = sys_get_temp_dir() . '/sharp-closing-redis-' . getmypid();
file_put_contents("$base.php", <<<'PHP'
<?php
$server = stream_socket_server("tcp://127.0.0.1:0");
echo stream_socket_get_name($server, false), "\n";
fflush(STDOUT);
$clients = [];
$buffers = [];
$seen = [];
$refused = $loading = 0;
while ($server || $clients) {
    $read = array_merge($server ? [$server] : [], $clients);
    $write = $except = [];
    stream_select($read, $write, $except, null);
    foreach ($read as $stream) {
        if ($stream === $server) {
            $client = stream_socket_accept($server);
            if ($refused > 0) {
                $refused--;
                fclose($client);
            } else {
                $clients[] = $client;
            }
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
        while (isset($clients[$key]) && preg_match("/^\*(\d+)\r\n/", $buffers[$key], $head)) {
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
            $name = strtoupper($words[0]);
            $seen[$name] = ($seen[$name] ?? 0) + 1;
            $close = in_array($name, ["CLOSE", "REFUSE", "LOADING", "DOWN", "INCRBY"], true);
            $reply = match ($name) {
                "PING" => $loading-- > 0 ? "-LOADING Redis is loading the dataset in memory\r\n" : "+PONG\r\n",
                "GET" => ":{$seen[$name]}\r\n",
                "SEEN" => ":" . ($seen[strtoupper($words[1])] ?? 0) . "\r\n",
                "INCRBY" => "",
                default => "+OK\r\n",
            };
            $refused += (int) ($name === "REFUSE");
            if ($name === "LOADING") {
                $loading = 1;
            }
            fwrite($stream, $reply);
            if ($close) {
                fclose($stream);
                unset($clients[$key], $buffers[$key]);
                if ($name === "DOWN") {
                    fclose($server);
                    $server = null;
                }
                echo "closed\n";
                fflush(STDOUT);
            }
        }
    }
}
PHP);

$server = proc_open([PHP_BINARY, "$base.php"], [1 => ['pipe', 'w']], $pipes);
$url = 'redis://' . trim(fgets($pipes[1]));

// Runs a command that ends the connection, and returns once the server has closed it and the I/O thread has read
// that close: it reads what already arrived before it gives another connection's reply.
function closing(RedisConnection $redis, string $name): void
{
    global $pipes, $other;
    $redis->command([$name]);
    fgets($pipes[1]);
    $other->command(['SEEN', $name]);
}

try {
    $redis = new SystemRedisConnection($url);
    $other = new SystemRedisConnection($url);

    closing($redis, 'CLOSE');
    echo 'idle close: GET seen ', $redis->command(['GET', 'k']), "\n";

    try {
        $redis->command(['INCRBY', 'k', '1']);
        echo "no throw\n";
    } catch (Sharp\IOException) {
        fgets($pipes[1]);
        echo 'lost reply: throws, INCRBY seen ', $redis->command(['SEEN', 'INCRBY']), "\n";
    }

    closing($redis, 'REFUSE');
    echo 'refused once: GET seen ', $redis->command(['GET', 'k']), "\n";

    closing($redis, 'LOADING');
    echo 'loading once: GET seen ', $redis->command(['GET', 'k']), ', PING seen ', $redis->command(['SEEN', 'PING']), "\n";

    $impatient = new SystemRedisConnection($url, Duration::ofMilliseconds(200));
    closing($impatient, 'DOWN');
    // The connection that asked `DOWN` to close is the one that now finds no server.
    $started = hrtime(true);
    try {
        $impatient->command(['GET', 'k']);
        echo "no throw\n";
    } catch (Sharp\IOException) {
        echo 'down: throws ', (hrtime(true) - $started) / 1e6 < 2000 ? 'within syncTimeout' : 'late', "\n";
    }
} finally {
    proc_terminate($server);
    proc_close($server);
    unlink("$base.php");
}
?>
--EXPECT--
idle close: GET seen 1
lost reply: throws, INCRBY seen 1
refused once: GET seen 2
loading once: GET seen 3, PING seen 5
down: throws within syncTimeout
