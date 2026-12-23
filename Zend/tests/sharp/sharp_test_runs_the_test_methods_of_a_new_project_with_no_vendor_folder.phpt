--TEST--
sharp test in a project sharp new console wrote runs its [Test] methods with no vendor folder and exits 0, exits 1 and names the line of a failed Expect.that, runs each argument of [Test(arguments: [...])] as a case, and runs a fresh object of the class for each case
--FILE--
<?php
require __DIR__ . '/sharp_run.inc';

$scratch = sys_get_temp_dir() . '/sharp-test-new-test-' . getmypid();
remove_project($scratch);
mkdir($scratch);
$scratch = realpath($scratch);
sharp_install($scratch);

[$output, $status] = sharp($scratch, 'new console hello');
echo "new: exit $status\n";

$hello = "$scratch/hello";
$run = function () use ($hello, $scratch): array {
    exec('cd ' . escapeshellarg($hello) . ' && exec ' . escapeshellarg("$scratch-install/bin/sharp") . ' --no-version-check --colors never test 2>&1', $output, $status);
    $output = array_filter($output, fn ($line) => !str_contains($line, ' INFO '));

    return [implode("\n", $output), $status];
};
$clean = fn (string $output) => preg_replace('/after \d+\.\d+ seconds/', 'after N seconds', str_replace($hello, '<hello>', $output));

[$output, $status] = $run();
echo $clean($output), "\nexit $status; vendor folder: ", is_dir("$hello/vendor") ? 'yes' : 'no', "\n";

file_put_contents("$hello/tests/CasesTests.sharp", <<<'SHARP'
namespace Tests;

import Sharp.Testing.Expect;
import Sharp.Testing.Test;

public class CasesTests
{
    private int count = 0;
    private int limit = 4;

    [Test(arguments: [1, 2, 3])]
    public void isUnderFour(int number)
    {
        Expect.that(number < this.limit);
    }

    [Test]
    public void countsOnAFreshObject()
    {
        this.count = this.count + 1;
        Expect.that(this.count == 1);
    }

    [Test]
    public void countsOnAFreshObjectAgain()
    {
        this.count = this.count + 1;
        Expect.that(this.count == 1);
    }
}

SHARP);
[$output, $status] = $run();
echo $clean($output), "\nexit $status\n";

file_put_contents("$hello/tests/ExpectTests.sharp", <<<'SHARP'
namespace Tests;

import Sharp.Testing.Expect;
import Sharp.Testing.Test;

public class ExpectTests
{
    [Test]
    public void requireGivesTheValue()
    {
        int? value = 7;
        Expect.that(Expect.require(value) == 7);
    }

    [Test]
    public void requireOfNullFails()
    {
        int? value = null;
        Expect.require(value);
    }

    [Test]
    public void throwsGivesTheThrown()
    {
        const thrown = Expect.throws<ArgumentException>(() => { throw new ArgumentException("no", "size"); });
        Expect.that(thrown.parameter != null);
    }

    [Test]
    public void throwsOfNothingFails()
    {
        Expect.throws<ArgumentException>(() => {});
    }
}

SHARP);
[$output, $status] = $run();
echo $clean($output), "\nexit $status\n";
unlink("$hello/tests/ExpectTests.sharp");

$commands = file_get_contents("$hello/tests/CommandsTests.sharp");
file_put_contents("$hello/tests/CommandsTests.sharp", str_replace('Hello from', 'Goodbye from', $commands));
[$output, $status] = $run();
echo $clean($output), "\nexit $status\n";

remove_install($scratch);
remove_project($scratch);
?>
--EXPECT--
new: exit 0
✔ Test run with 1 test passed after N seconds.
exit 0; vendor folder: no
✔ Test run with 5 tests passed after N seconds. Skipped 1 test this edit can't reach.
exit 0
✘ Test requireOfNullFails() recorded an issue at <hello>/tests/ExpectTests.sharp:19: Expectation failed: a value was required, and it is null
✘ Test throwsOfNothingFails() recorded an issue at <hello>/tests/ExpectTests.sharp:32: Expectation failed: the body threw nothing
✘ Test run with 4 tests failed after N seconds with 2 issues. Skipped 6 tests this edit can't reach.
exit 1
✘ Test greets() recorded an issue at <hello>/tests/CommandsTests.sharp:15: Expectation failed: (console.written → ["Hello from hello.\n"]) == (["Goodbye from hello.\n"] → ["Goodbye from hello.\n"])
✘ Test run with 1 test failed after N seconds with 1 issue. Skipped 5 tests this edit can't reach.
exit 1
