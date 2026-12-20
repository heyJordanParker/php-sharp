--TEST--
sharp test runs the tests on the engine of its own install, whatever php the PATH names, and an install with no engine prints the one error
--FILE--
<?php
require __DIR__ . '/sharp_run.inc';

$root = program_project('sharp-test-engine', 'vendor', [
    'composer.json' => '{"type": "project", "autoload": {"psr-4": {"App\\\\": "app/"}}, "autoload-dev": {"psr-4": {"Tests\\\\": "tests/"}}}' . "\n",
    'tests/EngineTests.sharp' => <<<'SHARP'
namespace Tests;

import Sharp.Testing.Expect;
import Sharp.Testing.Test;

public class EngineTests
{
    [Test]
    public void runsOnTheEngine() { Expect.that(this.one() == 1); }

    private int one() => 1;
}
SHARP,
]);
sharp_install($root);

// A plain php that only prints `plain`, first on the PATH.
$plain = "$root-plain";
mkdir($plain);
file_put_contents("$plain/php", "#!/bin/sh\necho plain\n");
chmod("$plain/php", 0755);

exec('export PATH=' . escapeshellarg($plain . ':' . getenv('PATH')) . '; ' . sharp_command($root, 'test') . ' 2>&1', $output, $status);
$output = array_filter($output, fn ($line) => !str_contains($line, ' INFO '));
echo preg_replace('/after \d+\.\d+ seconds/', 'after N seconds', implode("\n", $output)), "\nexit $status\n";

// An install with no engine.
unlink("$root-install/libexec/sharp/php-http");
[$output, $status] = sharp($root, 'test');
echo str_replace($root, '<root>', $output), "\nexit $status\n";

remove_install($root);
remove_project($plain);
remove_project($root);
?>
--EXPECT--
✔ Test run with 1 test passed after N seconds.
exit 0
error: <root>-install/libexec/sharp/php-http is missing, so <root>-install/bin/sharp is no install. Unpack the sharp release archive for this platform.
exit 1
