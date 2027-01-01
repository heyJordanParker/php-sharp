<?php
// The server of Calls.sharp, on a port for HTTP, one for TLS with the certificate sapi/http's tests serve, and one
// whose connections are never accepted. It prints the three, and answers by the path, waiting for nothing by time:
//
//   /echo     what it was asked, as JSON
//   /stream   its first chunk, and the rest once somebody asks for /go
//   /half     half of its body, and never the rest
//   /hang     nothing
//   /arrived  once it has a request for /hang, which no earlier /arrived answered for
//   /left     once a client left a /stream, a /half or a /hang open, which no earlier /left answered for
//   /found    a 302 to /echo
//   /kept     a 307 to /echo
//
// A request that names a whole URL, as a proxy gets it, is answered as /echo.

declare(strict_types=1);

const HEADERS = ['content-type', 'content-length', 'transfer-encoding', 'authorization', 'proxy-authorization', 'x-token'];

$certificates = $argv[1];
$tls = stream_context_create(['ssl' => ['local_cert' => "$certificates/site.pem", 'local_pk' => "$certificates/site.key"]]);
$plain = stream_socket_server('tcp://127.0.0.1:0');
$secure = stream_socket_server('tcp://127.0.0.1:0', context: $tls);
$silent = stream_socket_server('tcp://127.0.0.1:0');
foreach ([$plain, $secure, $silent] as $listener) {
    echo substr(strrchr(stream_socket_get_name($listener, false), ':'), 1), $listener === $silent ? "\n" : ' ';
}

/** One client's connection, and what it was asked last. */
final class Connection
{
    public string $bytes = '';
    /** The path of a request it holds open. */
    public ?string $open = null;

    public function __construct(public readonly mixed $socket) {}

    public function answer(string $body, string $status = '200 OK', string $headers = ''): void
    {
        @fwrite($this->socket, "HTTP/1.1 $status\r\n{$headers}content-length: " . strlen($body) . "\r\n\r\n$body");
    }

    public function chunk(string $bytes): void
    {
        @fwrite($this->socket, dechex(strlen($bytes)) . "\r\n$bytes\r\n");
    }
}

/** The body at the front of `$bytes`, and how long it is there, or null while it isn't whole. */
function body(array $headers, string $bytes): ?array
{
    if (($headers['transfer-encoding'] ?? '') !== 'chunked') {
        $length = (int) ($headers['content-length'] ?? 0);

        return strlen($bytes) < $length ? null : [substr($bytes, 0, $length), $length];
    }
    for ($body = '', $at = 0; ($end = strpos($bytes, "\r\n", $at)) !== false; $at = $end + 4 + $size) {
        $size = (int) hexdec(substr($bytes, $at, $end - $at));
        if (strlen($bytes) < $end + 4 + $size) {
            return null;
        }
        if ($size === 0) {
            return [$body, $end + 4];
        }
        $body .= substr($bytes, $end + 2, $size);
    }

    return null;
}

/** @var array<int, Connection> $connections */
$connections = [];
/** The connections that wait for what `arrived` and `left` count. */
$waiting = ['arrived' => [], 'left' => []];
$happened = ['arrived' => 0, 'left' => 0];

while (true) {
    $read = [$plain, $secure, ...array_column($connections, 'socket')];
    $write = $except = null;
    stream_select($read, $write, $except, null);
    foreach ($read as $socket) {
        if ($socket === $plain || $socket === $secure) {
            $accepted = stream_socket_accept($socket);
            if ($socket === $secure && !@stream_socket_enable_crypto($accepted, true, STREAM_CRYPTO_METHOD_TLS_SERVER)) {
                continue;
            }
            stream_set_blocking($accepted, false);
            $connections[(int) $accepted] = new Connection($accepted);
            continue;
        }
        $connection = $connections[(int) $socket];
        while (($bytes = fread($socket, 65536)) !== '' && $bytes !== false) {
            $connection->bytes .= $bytes;
        }
        if (feof($socket)) {
            $happened['left'] += (int) ($connection->open !== null);
            unset($connections[(int) $socket]);
            fclose($socket);
            continue;
        }
        while ($connection->open === null && ($end = strpos($connection->bytes, "\r\n\r\n")) !== false) {
            $lines = explode("\r\n", substr($connection->bytes, 0, $end));
            [$method, $target] = explode(' ', array_shift($lines));
            $headers = [];
            foreach ($lines as $line) {
                [$name, $value] = explode(':', $line, 2);
                $headers[strtolower($name)] = trim($value);
            }
            $taken = body($headers, substr($connection->bytes, $end + 4));
            if ($taken === null) {
                break;
            }
            $connection->bytes = substr($connection->bytes, $end + 4 + $taken[1]);
            $path = strtok($target, '?');
            switch ($path) {
                case '/stream':
                case '/half':
                case '/hang':
                    $connection->open = $path;
                    $happened['arrived'] += (int) ($path === '/hang');
                    if ($path === '/stream') {
                        fwrite($socket, "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\n");
                        $connection->chunk('data: first');
                    } elseif ($path === '/half') {
                        fwrite($socket, "HTTP/1.1 200 OK\r\ncontent-length: 9\r\n\r\nhalf");
                    }
                    break;
                case '/go':
                    foreach ($connections as $streaming) {
                        if ($streaming->open === '/stream') {
                            $streaming->chunk('data: second');
                            $streaming->chunk('');
                            $streaming->open = null;
                        }
                    }
                    $connection->answer('gone on');
                    break;
                case '/arrived':
                case '/left':
                    $waiting[substr($path, 1)][] = $connection;
                    break;
                case '/found':
                case '/kept':
                    $status = $path === '/found' ? '302 Found' : '307 Temporary Redirect';
                    $connection->answer('', $status, "location: /echo\r\n");
                    break;
                default:
                    $connection->answer(json_encode([
                        'method' => $method,
                        'target' => $target,
                        'headers' => (object) array_intersect_key($headers, array_flip(HEADERS)),
                        'body' => $taken[0],
                    ]), headers: "content-type: application/json\r\n");
            }
        }
    }
    foreach ($waiting as $what => $asked) {
        if ($asked !== [] && $happened[$what] > 0) {
            $happened[$what]--;
            array_shift($waiting[$what])->answer($what);
        }
    }
}
