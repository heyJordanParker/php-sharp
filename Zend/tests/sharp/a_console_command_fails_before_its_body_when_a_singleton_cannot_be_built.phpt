--TEST--
A console command whose app binds a singleton that can't be built fails before its body runs and names the singleton and its error, though no class the command builds takes it, and with a valid COURIER_LEVEL builds the singleton once and runs the body
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('singletons-at-start', 'vendor', [
    'app/Delivery/Courier.sharp' => <<<'SHARP'
namespace App.Delivery;

public class Courier
{
    public static Courier read(string level)
    {
        List<string> known = ["Information"];
        if (known.indexOf(level) == null) {
            throw new ArgumentException(`Courier: the courier level "${level}" is not Information`);
        }

        return new Courier();
    }
}

SHARP,
    'app/Module.sharp' => <<<'SHARP'
namespace App;

import App.Delivery.Courier;
import Sharp.System.Environment;

module
{
    singleton Courier(Environment environment) = Courier.read(environment.variable("COURIER_LEVEL") ?? "Information");
}

SHARP,
    'app/Console/Report.sharp' => <<<'SHARP'
namespace App.Console;

import Sharp.IO.Console;

public class Report
{
    public Report(private Console console) { }

    public void main()
    {
        this.console.writeLine("the body ran");
    }
}

SHARP,
]);

foreach (['info', 'Information'] as $level) {
    putenv("COURIER_LEVEL=$level");
    $php = escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' ' . getenv('TEST_PHP_EXTRA_ARGS');
    exec('cd ' . escapeshellarg($root) . " && $php app/Console/Report.sharp 2>&1", $output, $status);
    $text = implode("\n", $output);
    $output = [];
    echo "COURIER_LEVEL=$level\n";
    echo $status === 0 ? "  exits 0\n" : "  exits non-zero\n";
    echo str_contains($text, 'the body ran') ? "  runs the body\n" : "  runs no body\n";
    echo str_contains($text, 'The singleton') && str_contains(strtolower($text), 'courier') ? "  names the singleton\n" : "  names no singleton\n";
    echo str_contains($text, 'ArgumentException') && str_contains($text, 'the courier level "info" is not Information') ? "  names the ArgumentException\n" : "  names no ArgumentException\n";
}

remove_project($root);
?>
--EXPECT--
COURIER_LEVEL=info
  exits non-zero
  runs no body
  names the singleton
  names the ArgumentException
COURIER_LEVEL=Information
  exits 0
  runs the body
  names no singleton
  names no ArgumentException
