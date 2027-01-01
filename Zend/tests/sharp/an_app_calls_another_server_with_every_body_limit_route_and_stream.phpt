--TEST--
An app's calls to another server: each kind of body, a body and an answer that stream, redirects, a proxy, TLS roots of the call's own, each limit, and a cancelled call
--EXTENSIONS--
openssl
--FILE--
<?php
require __DIR__ . '/program.inc';

// sharp/bin/native-program runs the same program as a native one.
$root = program_project('http-client', 'vendor', [
    'app/Commands.sharp' => file_get_contents(__DIR__ . '/HttpClient/Calls.sharp'),
    'app/Echoed.sharp' => file_get_contents(__DIR__ . '/HttpClient/Echoed.sharp'),
]);

$certificates = dirname(__DIR__, 3) . '/sapi/http/tests/fixtures';
// The test's own settings are written for a shell, and `exec` leaves no shell to outlive the server.
$command = 'exec ' . escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' ' . getenv('TEST_PHP_EXTRA_ARGS') . ' '
    . escapeshellarg(__DIR__ . '/HttpClient/server.inc') . ' ' . escapeshellarg($certificates);
$server = proc_open($command, [1 => ['pipe', 'w']], $pipes);
[$plain, $secure, $silent] = explode(' ', trim(fgets($pipes[1])));
putenv("PLAIN_PORT=$plain");
putenv("SECURE_PORT=$secure");
putenv("SILENT_PORT=$silent");
putenv('ROOTS=' . file_get_contents("$certificates/site.pem"));

$php = escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' ' . getenv('TEST_PHP_EXTRA_ARGS');
passthru('cd ' . escapeshellarg($root) . " && $php app/Commands.sharp 2>&1", $status);
echo $status === 0 ? '' : "exit $status\n";
remove_project($root);

proc_terminate($server);
proc_close($server);
?>
--EXPECT_EXTERNAL--
HttpClient/expected.txt
