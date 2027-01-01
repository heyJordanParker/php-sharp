--TEST--
A request connects to the address it names, with the URL's host in TLS and in Host, limits its connect alone, and follows redirects only when it says so
--EXTENSIONS--
openssl
--FILE--
<?php
require __DIR__ . '/program.inc';

// Two http servers share one port, one on each loopback address. A third serves TLS with a certificate for
// shop.example alone, and a fourth socket is never accepted, so its TLS handshake never answers.
const SERVER = <<<'PHP'
<?php
[, $certificate] = $argv;
$context = stream_context_create(['ssl' => ['local_cert' => $certificate, 'capture_peer_cert' => false,
    'SNI_server_certs' => ['shop.example' => $certificate, 'other.example' => $certificate]]]);
$first = stream_socket_server('tcp://127.0.0.1:0');
$port = (int) substr(strrchr(stream_socket_get_name($first, false), ':'), 1);
$second = stream_socket_server("tcp://[::1]:$port");
$secure = stream_socket_server('tcp://127.0.0.1:0');
$silent = stream_socket_server('tcp://127.0.0.1:0');
$named = fn ($socket) => (int) substr(strrchr(stream_socket_get_name($socket, false), ':'), 1);
echo $port, ' ', $named($secure), ' ', $named($silent), "\n";

$listeners = ['first' => $first, 'second' => $second, 'secure' => $secure];
$open = [];
while (true) {
    $read = array_merge(array_values($listeners), array_column($open, 'socket'));
    $write = $except = null;
    stream_select($read, $write, $except, null);
    foreach ($read as $socket) {
        $name = array_search($socket, $listeners, true);
        if ($name !== false) {
            $accepted = stream_socket_accept($socket);
            $sni = '';
            if ($name === 'secure') {
                stream_context_set_option($accepted, ['ssl' => ['local_cert' => $certificate]]);
                if (!@stream_socket_enable_crypto($accepted, true, STREAM_CRYPTO_METHOD_TLS_SERVER)) {
                    continue;
                }
                $sni = stream_context_get_options($accepted)['ssl']['SNI_server_name'] ?? '';
            }
            $open[(int) $accepted] = ['socket' => $accepted, 'server' => $name, 'sni' => $sni, 'bytes' => ''];
            continue;
        }
        $key = (int) $socket;
        $chunk = fread($socket, 65536);
        if ($chunk === '' || $chunk === false) {
            if (feof($socket)) {
                fclose($socket);
                unset($open[$key]);
            }
            continue;
        }
        $open[$key]['bytes'] .= $chunk;
        [$head, $body] = explode("\r\n\r\n", $open[$key]['bytes'], 2) + [1 => null];
        if ($body === null) {
            continue;
        }
        $headers = [];
        foreach (array_slice(explode("\r\n", $head), 1) as $line) {
            [$header, $value] = explode(':', $line, 2);
            $headers[strtolower($header)] = trim($value);
        }
        if (strlen($body) < (int) ($headers['content-length'] ?? 0)) {
            continue;
        }
        $open[$key]['bytes'] = '';
        [$method, $path] = explode(' ', $head);
        $status = '200 OK';
        $extra = '';
        if (preg_match('~^/r(30[27])$~', $path, $found)) {
            $status = "$found[1] Moved";
            $extra = "Location: http://[::1]:$port/seen\r\n";
        } elseif ($path === '/relative') {
            $status = '302 Found';
            $extra = "Location: seen\r\n";
        }
        if ($path === '/slow') {
            usleep(1_500_000);
        }
        $server = $open[$key]['server'];
        $answer = $path === '/seen'
            ? implode(' ', [$server, $method, $headers['authorization'] ?? '-', $headers['content-type'] ?? '-', $body === '' ? '-' : $body])
            : ($server === 'secure' ? "host={$headers['host']}" : $server);
        fwrite($socket, "HTTP/1.1 $status\r\n{$extra}Content-Length: " . strlen($answer) . "\r\n\r\n$answer");
    }
}
PHP;

const PROGRAM = <<<'SHARP'
#!/usr/bin/env php
namespace App.Console;

import Sharp.CommandLine.Console;
import Sharp.Net.Http;
import Sharp.Net.HttpMethod;
import Sharp.Net.HttpRequest;
import Sharp.Net.IpAddress;
import Sharp.Time.Duration;

public class Probe
{
    public Probe(
        private Console console,
        private Http http,
    ) {}

    public async void main()
    {
        const v4 = IpAddress.parse("127.0.0.1").unwrap();
        const v6 = IpAddress.parse("::1").unwrap();
        const shop = "https://shop.example:SECURE/";
        await this.send(new HttpRequest(HttpMethod.Get, shop, connectTo: v4));
        await this.send(new HttpRequest(HttpMethod.Get, "https://wrong.example:SECURE/", connectTo: v4));
        await this.send(new HttpRequest(HttpMethod.Get, "http://shop.example:PORT/", connectTo: v4));
        await this.send(new HttpRequest(HttpMethod.Get, "http://shop.example:PORT/", connectTo: v6));
        // A connection to 127.0.0.1 is kept, and the request that names ::1 for the same host takes none of it.
        await this.send(new HttpRequest(HttpMethod.Get, "http://127.0.0.1:PORT/"));
        await this.send(new HttpRequest(HttpMethod.Get, "http://127.0.0.1:PORT/", connectTo: v6));
        await this.send(new HttpRequest(
            HttpMethod.Get, "https://shop.example:SILENT/", connectTo: v4,
            timeout: Duration.ofSeconds(30), connectTimeout: Duration.ofMilliseconds(300),
        ));
        await this.send(new HttpRequest(
            HttpMethod.Get, "http://127.0.0.1:PORT/slow", connectTimeout: Duration.ofSeconds(1),
        ));
        await this.send(new HttpRequest(HttpMethod.Get, "http://127.0.0.1:PORT/r302"));
        for (const path of ["r302", "r307"]) {
            await this.send(new HttpRequest(
                HttpMethod.Post, `http://127.0.0.1:PORT/${path}`,
                ["Authorization": "secret", "Content-Type": "text/plain"], "paid".toBytes(), allowAutoRedirect: true,
            ));
        }
        await this.send(new HttpRequest(HttpMethod.Get, "http://127.0.0.1:PORT/relative", allowAutoRedirect: true));
        try {
            new HttpRequest(HttpMethod.Get, shop, connectTo: v4, allowAutoRedirect: true);
        } catch (ArgumentException error) {
            this.console.writeLine(error.getMessage());
        }
    }

    private async void send(HttpRequest request)
    {
        try {
            const response = await this.http.send(request);
            this.console.writeLine(`${response.status} ${response.body.toText()}`);
        } catch (IOException error) {
            this.console.writeLine(error.getMessage());
        }
    }
}

SHARP;

// An authority, and the certificate and key it signs for shop.example, in one file the server reads.
$folder = sys_get_temp_dir() . '/http-checked-address-' . getmypid();
mkdir($folder);
file_put_contents("$folder/openssl.cnf", <<<'CNF'
[req]
distinguished_name = name
[name]
[authority]
basicConstraints = critical, CA:TRUE
keyUsage = critical, keyCertSign
[leaf]
basicConstraints = critical, CA:FALSE
keyUsage = critical, digitalSignature
extendedKeyUsage = serverAuth
subjectAltName = DNS:shop.example
CNF);
$options = ['config' => "$folder/openssl.cnf", 'digest_alg' => 'sha256', 'private_key_type' => OPENSSL_KEYTYPE_EC,
    'curve_name' => 'prime256v1'];
$authorityKey = openssl_pkey_new($options);
$authority = openssl_csr_sign(openssl_csr_new(['commonName' => 'Test authority'], $authorityKey, $options), null,
    $authorityKey, 2, ['x509_extensions' => 'authority'] + $options, 1);
$key = openssl_pkey_new($options);
$leaf = openssl_csr_sign(openssl_csr_new(['commonName' => 'shop.example'], $key, $options), $authority,
    $authorityKey, 2, ['x509_extensions' => 'leaf'] + $options, 2);
openssl_x509_export($authority, $authorityPem);
openssl_x509_export($leaf, $leafPem);
openssl_pkey_export($key, $keyPem, null, $options);
file_put_contents("$folder/authority.pem", $authorityPem);
file_put_contents("$folder/server.pem", $leafPem . $keyPem);
file_put_contents("$folder/server.php", SERVER);

// The test's own settings are written for a shell, and `exec` leaves no shell to outlive the server.
$command = 'exec ' . escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' ' . getenv('TEST_PHP_EXTRA_ARGS') . ' '
    . escapeshellarg("$folder/server.php") . ' ' . escapeshellarg("$folder/server.pem");
$server = proc_open($command, [1 => ['pipe', 'w']], $pipes);
[$port, $secure, $silent] = explode(' ', trim(fgets($pipes[1])));
// The client trusts the authorities of this file.
putenv("SSL_CERT_FILE=$folder/authority.pem");

$root = program_project('http-checked-address', 'vendor', [
    'app/Console/Probe.sharp' => str_replace(['PORT', 'SECURE', 'SILENT'], [$port, $secure, $silent], PROGRAM),
]);
run_program($root, 'app/Console/Probe.sharp');

proc_terminate($server);
proc_close($server);
remove_project($root);
array_map('unlink', glob("$folder/*"));
rmdir($folder);
?>
--EXPECTF--
php app/Console/Probe.sharp
  200 host=shop.example:%d
  Http.send: https://wrong.example:%d/ failed: %Acertificate%A
  200 first
  200 second
  200 first
  200 second
  Http.send: https://shop.example:%d/ failed: no connection within 300 milliseconds
  200 first
  302 first
  200 second GET - - -
  200 second POST - text/plain paid
  200 first GET - - -
  HttpRequest: `connectTo` with `allowAutoRedirect` would follow a redirect to an address nobody checked. Read the answer's `location`, check its address, and send a new request.
exit 0
