--TEST--
Async.parallel stops the calls beside one that throws at their next await, runs each one's finally, and throws the error
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('parallel-sibling-throws', 'vendor', [
    'app/Console/Probe.sharp' => <<<'SHARP'
namespace App.Console;

import Sharp.IO.Console;
import Sharp.System.ExitCode;
import Sharp.Time.Clock;
import Sharp.Time.Duration;

import RuntimeException;

public class Probe
{
    public Probe(private Console console, private Clock clock) {}

    public async ExitCode main()
    {
        try {
            await Async.parallel(this.slow("first"), this.fail(), this.slow("second"));
        } catch (RuntimeException failure) {
            this.console.writeLine(failure.getMessage());
        }

        return ExitCode.success;
    }

    private async string slow(string name)
    {
        try {
            await this.clock.sleep(Duration.ofSeconds(30));

            return name;
        } finally {
            this.console.writeLine(`${name} cleaned up`);
        }
    }

    private async string fail()
    {
        await this.clock.sleep(Duration.ofMilliseconds(50));

        throw new RuntimeException("the call failed");
    }
}

SHARP,
]);

$start = microtime(true);
run_program($root, 'app/Console/Probe.sharp');
echo microtime(true) - $start < 20 ? "no wait for the slow calls\n" : "waited\n";

remove_project($root);
?>
--EXPECT--
php app/Console/Probe.sharp
  first cleaned up
  second cleaned up
  the call failed
exit 0
no wait for the slow calls
