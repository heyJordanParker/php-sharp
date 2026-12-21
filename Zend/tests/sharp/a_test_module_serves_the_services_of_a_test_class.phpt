--TEST--
A test module binds a fake for the services a [Test] class takes in its constructor, and each test gets its own
--FILE--
<?php
require __DIR__ . '/sharp_run.inc';

$scratch = sys_get_temp_dir() . '/sharp-test-module-serves-' . getmypid();
remove_project($scratch);
mkdir($scratch);
$scratch = realpath($scratch);
sharp_install($scratch);

sharp($scratch, 'new console hello');
$hello = "$scratch/hello";
mkdir("$hello/app/Mail", 0777, true);
file_put_contents("$hello/app/Mail/Mailer.sharp", "namespace App.Mail;\n\ninternal effect abstract class Mailer\n{\n}\n");
file_put_contents("$hello/app/Mail/SmtpMailer.sharp", "namespace App.Mail;\n\ninternal effect class SmtpMailer : Mailer\n{\n}\n");
file_put_contents("$hello/app/Mail/Module.sharp", "namespace App.Mail;\n\nmodule\n{\n    singleton Mailer = SmtpMailer;\n}\n");
file_put_contents("$hello/tests/FakeMailer.sharp", "namespace App.Mail;\n\npublic class FakeMailer : Mailer\n{\n}\n");
file_put_contents("$hello/tests/MailTests.sharp", <<<'SHARP'
namespace App.Mail;

import Sharp.Testing.Expect;
import Sharp.Testing.Test;

module : App.Mail
{
    singleton Mailer = FakeMailer;
}

public class MailTests
{
    public MailTests(private Mailer mailer) { }

    [Test]
    public void runsOnTheFake()
    {
        Expect.that(this.mailer is FakeMailer);
    }
}
SHARP);

exec('cd ' . escapeshellarg($hello) . ' && exec ' . escapeshellarg("$scratch-install/bin/sharp") . ' --no-version-check --colors never test 2>&1', $output, $status);
$output = array_filter($output, fn ($line) => !str_contains($line, ' INFO '));
echo preg_replace('/after \d+\.\d+ seconds/', 'after N seconds', str_replace($hello, '<hello>', implode("\n", $output))), "\nexit $status\n";

remove_install($scratch);
remove_project($scratch);
?>
--EXPECT--
✔ Test run with 2 tests passed after N seconds.
exit 0
