--TEST--
A console command that reaches a singleton through a transient service fails before its body runs when the singleton can't be built, and names the singleton and its error, a command that reaches no singleton builds none of them and runs its body, and with a valid COURIER_LEVEL the first builds the singleton once and runs its body
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('singletons-at-start', 'vendor', [
    'app/Delivery/Courier.sharp' => <<<'SHARP'
namespace App.Delivery;

import Sharp.CommandLine.Console;

public class Courier
{
    public static Courier read(string level, Console console)
    {
        console.writeLine("courier built");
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
import App.Delivery.Dispatch;
import Sharp.CommandLine.Console;
import Sharp.System.Environment;

module
{
    singleton Courier(Environment environment, Console console) =
        Courier.read(environment.variable("COURIER_LEVEL") ?? "Information", console);
    transient Dispatch(Courier courier) = new Dispatch(courier);
}

SHARP,
    'app/Delivery/Dispatch.sharp' => <<<'SHARP'
namespace App.Delivery;

public class Dispatch
{
    public Dispatch(Courier courier) { }
}

SHARP,
    'app/Console/Hello.sharp' => <<<'SHARP'
namespace App.Console;

import Sharp.CommandLine.Console;

public class Hello
{
    public Hello(private Console console) { }

    public void main()
    {
        this.console.writeLine("the body ran");
    }
}

SHARP,
    'app/Console/Report.sharp' => <<<'SHARP'
namespace App.Console;

import App.Delivery.Dispatch;
import Sharp.CommandLine.Console;

public class Report
{
    public Report(private Console console, Dispatch dispatch) { }

    public void main()
    {
        this.console.writeLine("the body ran");
    }
}

SHARP,
]);

foreach (['info', 'Information'] as $level) {
    putenv("COURIER_LEVEL=$level");
    foreach (['Report', 'Hello'] as $command) {
        $php = escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' ' . getenv('TEST_PHP_EXTRA_ARGS');
        exec('cd ' . escapeshellarg($root) . " && $php app/Console/$command.sharp 2>&1", $output, $status);
        $text = implode("\n", $output);
        $output = [];
        echo "$command with COURIER_LEVEL=$level\n";
        echo $status === 0 ? "  exits 0\n" : "  exits non-zero\n";
        echo '  builds the courier ', substr_count($text, 'courier built'), " times\n";
        echo str_contains($text, 'the body ran') ? "  runs the body\n" : "  runs no body\n";
        echo str_contains($text, 'The singleton') && str_contains(strtolower($text), 'courier') ? "  names the singleton\n" : "  names no singleton\n";
        echo str_contains($text, 'ArgumentException') && str_contains($text, 'the courier level "info" is not Information') ? "  names the ArgumentException\n" : "  names no ArgumentException\n";
    }
}

remove_project($root);
?>
--EXPECT--
Report with COURIER_LEVEL=info
  exits non-zero
  builds the courier 1 times
  runs no body
  names the singleton
  names the ArgumentException
Hello with COURIER_LEVEL=info
  exits 0
  builds the courier 0 times
  runs the body
  names no singleton
  names no ArgumentException
Report with COURIER_LEVEL=Information
  exits 0
  builds the courier 1 times
  runs the body
  names no singleton
  names no ArgumentException
Hello with COURIER_LEVEL=Information
  exits 0
  builds the courier 0 times
  runs the body
  names no singleton
  names no ArgumentException
