--TEST--
A console command whose app binds a singleton that can't be built fails before its body runs and names the singleton and its error, though no class the command builds takes it, and with a valid MAIL_LEVEL builds the singleton once and runs the body
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('singletons-at-start', 'vendor', [
    'app/Mail/Mailer.sharp' => <<<'SHARP'
namespace App.Mail;

public class Mailer
{
    public static Mailer read(string level)
    {
        List<string> known = ["Information"];
        if (known.indexOf(level) == null) {
            throw new ValueError(`Mailer: the mail level "${level}" is not Information`);
        }

        return new Mailer();
    }
}

SHARP,
    'app/Module.sharp' => <<<'SHARP'
namespace App;

import App.Mail.Mailer;
import Sharp.System.Environment;

module
{
    singleton Mailer(Environment environment) = Mailer.read(environment.variable("MAIL_LEVEL") ?? "Information");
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
    putenv("MAIL_LEVEL=$level");
    $php = escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' ' . getenv('TEST_PHP_EXTRA_ARGS');
    exec('cd ' . escapeshellarg($root) . " && $php app/Console/Report.sharp 2>&1", $output, $status);
    $text = implode("\n", $output);
    $output = [];
    echo "MAIL_LEVEL=$level\n";
    echo $status === 0 ? "  exits 0\n" : "  exits non-zero\n";
    echo str_contains($text, 'the body ran') ? "  runs the body\n" : "  runs no body\n";
    echo str_contains($text, 'The singleton') && str_contains($text, 'mailer') ? "  names the singleton\n" : "  names no singleton\n";
    echo str_contains($text, 'ValueError') && str_contains($text, 'the mail level "info" is not Information') ? "  names the ValueError\n" : "  names no ValueError\n";
}

remove_project($root);
?>
--EXPECT--
MAIL_LEVEL=info
  exits non-zero
  runs no body
  names the singleton
  names the ValueError
MAIL_LEVEL=Information
  exits 0
  runs the body
  names no singleton
  names no ValueError
