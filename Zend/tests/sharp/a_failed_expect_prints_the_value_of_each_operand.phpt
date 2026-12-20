--TEST--
A failed Expect.that of a comparison prints the value of each operand that is not a literal, as Swift Testing's #expect does, and evaluates each operand once
--FILE--
<?php
require __DIR__ . '/sharp_run.inc';

$scratch = sys_get_temp_dir() . '/sharp-expect-operands-' . getmypid();
remove_project($scratch);
mkdir($scratch);
$scratch = realpath($scratch);
sharp_install($scratch);

sharp($scratch, 'new console hello');
$hello = "$scratch/hello";
file_put_contents("$hello/tests/OperandsTests.sharp", <<<'SHARP'
namespace Tests;

import Sharp.Testing.Expect;
import Sharp.Testing.Test;

public class OperandsTests
{
    private int calls = 0;

    [Test]
    public void formatsTheCode()
    {
        Expect.that(OperandsTests.format(123456) == this.expected());
    }

    [Test]
    public void ordersTwoCalls()
    {
        Expect.that(this.five() < this.three());
    }

    [Test]
    public void callsEachOperandOnce()
    {
        Expect.that(this.five() == this.five());
    }

    [Test]
    public void holdsWhenTheOperandsAgree()
    {
        Expect.that(this.three() == 3);
    }

    private static string format(int code)
    {
        return "123-654";
    }

    private int five()
    {
        this.calls = this.calls + 1;

        return 5 + this.calls - 1;
    }

    private string expected()
    {
        return "123-456";
    }

    private int three()
    {
        return 3;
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
✘ Test formatsTheCode() recorded an issue at <hello>/tests/OperandsTests.sharp:13: Expectation failed: (OperandsTests.format(123456) → "123-654") == (this.expected() → "123-456")
✘ Test ordersTwoCalls() recorded an issue at <hello>/tests/OperandsTests.sharp:19: Expectation failed: (this.five() → 5) < (this.three() → 3)
✘ Test callsEachOperandOnce() recorded an issue at <hello>/tests/OperandsTests.sharp:25: Expectation failed: (this.five() → 5) == (this.five() → 6)
✘ Test run with 5 tests failed after N seconds with 3 issues.
exit 1
