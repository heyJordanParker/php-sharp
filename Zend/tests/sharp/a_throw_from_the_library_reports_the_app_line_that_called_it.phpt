--TEST--
A throw from the standard library that escapes main, because the program's code gave it a bad argument, reports the line of the program's code that called it, never a line inside vendor/, as Rust's #[track_caller] reports a panic at the caller's code
--FILE--
<?php
require __DIR__ . '/program.inc';

$library = dirname(__DIR__, 3) . '/sharp/composer/library/Sharp';
$root = program_project('a-throw-from-the-library', 'vendor', [
    'vendor/heyjordanparker/php-sharp-composer/library/Sharp/CommandLine/ExitCode.sharp' =>
        file_get_contents("$library/CommandLine/ExitCode.sharp"),
    'app/Console/Status.sharp' => <<<'SHARP'
namespace App.Console;

import Sharp.System.Environment;
import Sharp.CommandLine.ExitCode;

public class Status
{
    public Status(private Environment environment) { }

    public ExitCode main()
    {
        return new ExitCode(this.environment.arguments().count() + 299);
    }
}

SHARP,
]);

$php = escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' ' . getenv('TEST_PHP_EXTRA_ARGS');
exec('cd ' . escapeshellarg($root) . " && $php app/Console/Status.sharp 2>stderr.txt", $output, $status);
echo "php app/Console/Status.sharp: exit $status\n";
foreach ($output as $line) {
    echo "  stdout: $line\n";
}
foreach (explode("\n", rtrim(file_get_contents("$root/stderr.txt"))) as $line) {
    echo "  stderr: $line\n";
}

remove_project($root);
?>
--EXPECT--
php app/Console/Status.sharp: exit 101
  stderr: error: ArgumentException: ExitCode: the code 300 is not from 0 to 255
  stderr:   at app/Console/Status.sharp:12
