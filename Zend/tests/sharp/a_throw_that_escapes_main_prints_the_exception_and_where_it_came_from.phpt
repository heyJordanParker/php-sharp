--TEST--
A throw that escapes a PHP# program's main prints "error: " with the exception's type and message, then "  at " with the file and line it came from, on stderr, and exits 101, as Rust's panic does. Its stack trace follows only under SHARP_BACKTRACE=1, as RUST_BACKTRACE gives Rust's
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('a-throw-that-escapes-main', 'vendor', [
    'app/Console/Words.sharp' => <<<'SHARP'
namespace App.Console;

import Sharp.IO.Console;
import Sharp.System.Environment;

public class Words
{
    public Words(private Console console, private Environment environment) { }

    public void main()
    {
        this.console.writeLine(this.environment.arguments().getOrNull(1) ?? throw new ArgumentOutOfRangeException("index", "Undefined array key 1"));
    }
}

SHARP,
]);

foreach (['', 'SHARP_BACKTRACE=1 '] as $environment) {
    $php = escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' ' . getenv('TEST_PHP_EXTRA_ARGS');
    exec('cd ' . escapeshellarg($root) . " && {$environment}$php app/Console/Words.sharp 2>stderr.txt", $output, $status);
    echo "{$environment}php app/Console/Words.sharp: exit $status\n";
    foreach ($output as $line) {
        echo "  stdout: $line\n";
    }
    foreach (explode("\n", rtrim(file_get_contents("$root/stderr.txt"))) as $line) {
        echo "  stderr: $line\n";
    }
    $output = [];
}

remove_project($root);
?>
--EXPECTF--
php app/Console/Words.sharp: exit 101
  stderr: error: ArgumentOutOfRangeException: Undefined array key 1
  stderr:   at app/Console/Words.sharp:12
SHARP_BACKTRACE=1 php app/Console/Words.sharp: exit 101
  stderr: error: ArgumentOutOfRangeException: Undefined array key 1
  stderr:   at app/Console/Words.sharp:12
  stderr: Stack trace:
  stderr: #0 [internal function]: App\Console\Words->main()
%A
