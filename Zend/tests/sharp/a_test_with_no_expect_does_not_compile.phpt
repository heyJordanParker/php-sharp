--TEST--
A [Test] method with no Expect.that, Expect.require or Expect.throws is a compile error that names what to write
--FILE--
<?php
require __DIR__ . '/sharp_run.inc';

$scratch = sys_get_temp_dir() . '/sharp-sharp-no-expect-' . getmypid();
remove_project($scratch);
mkdir($scratch);
$scratch = realpath($scratch);
sharp_install($scratch);

sharp($scratch, 'new console hello');
$hello = "$scratch/hello";
file_put_contents("$hello/tests/NothingTests.sharp", <<<'SHARP'
namespace Tests;

import Sharp.Testing.Test;

public class NothingTests
{
    [Test]
    public void proves()
    {
        const total = 1 + 1;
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
tests/NothingTests.sharp:8:17:error - test-without-expect: A test with no `Expect` check proves nothing.
exit 1
