--TEST--
A test module that binds a real effect is a compile error that names the fake to bind
--FILE--
<?php
require __DIR__ . '/sharp_run.inc';

$scratch = sys_get_temp_dir() . '/sharp-sharp-real-effect-' . getmypid();
remove_project($scratch);
mkdir($scratch);
$scratch = realpath($scratch);
sharp_install($scratch);

sharp($scratch, 'new console hello');
$hello = "$scratch/hello";
file_put_contents("$hello/tests/ClockTests.sharp", <<<'SHARP'
namespace Tests;

import Sharp.Testing.Expect;
import Sharp.Testing.Test;
import Sharp.Time.Clock;
import Sharp.Time.SystemClock;

module : Tests
{
    singleton Clock = SystemClock;
}

public class ClockTests
{
    public ClockTests(private Clock clock) { }

    [Test]
    public void reads()
    {
        Expect.that(this.clock.now() == this.clock.now());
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
tests/ClockTests.sharp:10:23:error - real-effect-in-test: `SystemClock` is a real effect, and a test runs on fakes.
exit 1
