--TEST--
A return in a [Test] method is a compile error, and a return inside a nested function is not
--FILE--
<?php
require __DIR__ . '/sharp_run.inc';

$scratch = sys_get_temp_dir() . '/sharp-sharp-test-return-' . getmypid();
remove_project($scratch);
mkdir($scratch);
$scratch = realpath($scratch);
sharp_install($scratch);

sharp($scratch, 'new console hello');
$hello = "$scratch/hello";
file_put_contents("$hello/tests/LeavesTests.sharp", <<<'SHARP'
namespace Tests;

import Sharp.Testing.Expect;
import Sharp.Testing.Test;

public class LeavesTests
{
    [Test]
    public void leaves()
    {
        const double = (int number) => { return number * 2; };
        Expect.that(double(2) == 4);
        return;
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
tests/LeavesTests.sharp:13:9:error - test-early-return: A test runs to its end: a `return` skips its checks, and PHP# has no skip.
exit 1
