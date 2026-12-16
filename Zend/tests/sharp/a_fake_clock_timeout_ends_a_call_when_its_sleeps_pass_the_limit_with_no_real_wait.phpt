--TEST--
FakeClock.timeout gives Ok to a call whose sleeps end by the limit and Err(TimedOut) to one that sleeps past it, and the clock only moves by hand
--FILE--
<?php
require __DIR__ . '/program.inc';

$root = program_project('fake-clock-timeout', 'vendor', [
    'app/Module.sharp' => <<<'SHARP'
namespace App;

import Sharp.Testing.FakeClock;
import Sharp.Time.Clock;
import Sharp.Time.Instant;

module
{
    singleton Clock = new FakeClock(Instant.ofEpochMilliseconds(0));
    transient Napper(Clock clock) = new Napper(clock);
}

SHARP,
    'app/Napper.sharp' => <<<'SHARP'
namespace App;

import Sharp.Time.Clock;
import Sharp.Time.Duration;

public class Napper
{
    public Napper(private Clock clock) {}

    internal async string nap(int seconds)
    {
        await this.clock.sleep(Duration.ofSeconds(seconds));

        return `slept ${seconds}`;
    }
}

SHARP,
    'app/Console/Probe.sharp' => <<<'SHARP'
namespace App.Console;

import App.Napper;
import Sharp.IO.Console;
import Sharp.System.ExitCode;
import Sharp.Time.Clock;
import Sharp.Time.Duration;
import Sharp.Time.TimedOut;

public class Probe
{
    public Probe(private Console console, private Clock clock, private Napper napper) {}

    public async ExitCode main()
    {
        for (const seconds of [1, 2, 3, 3600]) {
            const result = await this.clock.timeout(Duration.ofSeconds(2), this.napper.nap(seconds));
            match (result) {
                Result.Ok(string text) => this.console.writeLine(text),
                Result.Err(TimedOut failure) => this.console.writeLine(`${seconds}: timed out`),
            }
        }

        return ExitCode.success;
    }
}

SHARP,
]);

$start = microtime(true);
run_program($root, 'app/Console/Probe.sharp');
echo microtime(true) - $start < 30 ? "no real wait\n" : "waited\n";

remove_project($root);
?>
--EXPECT--
php app/Console/Probe.sharp
  slept 1
  slept 2
  3: timed out
  3600: timed out
exit 0
no real wait
