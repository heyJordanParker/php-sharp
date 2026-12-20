--TEST--
A test module that replaces a class that is no effect is a compile error that names the effects a test may replace
--FILE--
<?php
require __DIR__ . '/sharp_run.inc';

$scratch = sys_get_temp_dir() . '/sharp-sharp-no-effect-' . getmypid();
remove_project($scratch);
mkdir($scratch);
$scratch = realpath($scratch);
sharp_install($scratch);

sharp($scratch, 'new console hello');
$hello = "$scratch/hello";
mkdir("$hello/app/Mail", 0777, true);
file_put_contents("$hello/app/Mail/Mailbox.sharp", "namespace App.Mail;\n\npublic class Mailbox\n{\n    internal int size() => 3;\n}\n");
file_put_contents("$hello/app/Mail/Module.sharp", "namespace App.Mail;\n\nmodule\n{\n    singleton Mailbox = Mailbox;\n}\n");
file_put_contents("$hello/tests/FakeMailbox.sharp", "namespace App.Mail;\n\npublic class FakeMailbox : Mailbox\n{\n}\n");
file_put_contents("$hello/tests/MailTests.sharp", <<<'SHARP'
namespace App.Mail;

import Sharp.Testing.Expect;
import Sharp.Testing.Test;

module : App.Mail
{
    singleton Mailbox = FakeMailbox;
}

public class MailTests
{
    public MailTests(private Mailbox mailer) { }

    [Test]
    public void sends()
    {
        Expect.that(this.mailer.size() == 3);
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
tests/MailTests.sharp:8:5:error - test-replaces-non-effect: A test replaces only an effect, and `Mailbox` is no effect: `app/Mail/Module.sharp` binds it.
exit 1
