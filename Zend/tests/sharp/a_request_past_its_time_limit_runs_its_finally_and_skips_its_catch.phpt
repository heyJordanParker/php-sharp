--TEST--
A program past its time limit while it awaits a call runs the finally of the call's chain, its await included, and skips every catch, then ends with the time-limit error
--FILE--
<?php
require __DIR__ . '/program.inc';
require __DIR__ . '/../../../sapi/cli/tests/php_cli_server.inc';

php_cli_server_start(<<<'PHP'
    if (parse_url($_SERVER['REQUEST_URI'], PHP_URL_PATH) === '/slow') {
        sleep(4);
    }
    echo 'done';
    PHP);
$base = 'http://' . PHP_CLI_SERVER_ADDRESS;

$root = program_project('async-time-limit', 'vendor', [
    'app/Console/Probe.sharp' => str_replace('BASE', $base, <<<'SHARP'
namespace App.Console;

import Sharp.CommandLine.Console;
import Sharp.Net.Http;

public class Probe
{
    public Probe(private Console console, private Http http) {}

    public async void main()
    {
        try {
            await this.http.get("BASE/slow");
            this.console.writeLine("returned");
        } catch (Throwable error) {
            this.console.writeLine("catch");
        } finally {
            const answer = await this.http.get("BASE/fast");
            this.console.writeLine(`finally ${answer.status}`);
        }
    }
}

SHARP),
]);

$php = escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' ' . getenv('TEST_PHP_EXTRA_ARGS');
exec('cd ' . escapeshellarg($root) . " && $php -d max_execution_time=1 app/Console/Probe.sharp 2>&1", $output, $status);
foreach ($output as $line) {
    if (preg_match('/^(finally|catch|returned)/', $line) === 1) {
        echo $line, "\n";
    } elseif (str_contains($line, 'Maximum execution time of 1 second exceeded')) {
        echo "Maximum execution time of 1 second exceeded\n";
    }
}
echo "exit $status\n";

remove_project($root);
?>
--EXPECT--
finally 200
Maximum execution time of 1 second exceeded
exit 101
