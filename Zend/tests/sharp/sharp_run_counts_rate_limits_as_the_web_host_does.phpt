--TEST--
sharp run <file.sharp> gives SystemRateLimits the count the web host gives it: the third permit of two is refused, and a reset admits again
--FILE--
<?php
require __DIR__ . '/sharp_run.inc';

const LIMITED = <<<'SHARP'
namespace App;

import Sharp.IO.Console;
import Sharp.Net.RateLimits;
import Sharp.System.ExitCode;
import Sharp.Time.Duration;

public class Commands
{
    public Commands(
        private Console console,
        private RateLimits limits,
    ) {}

    public ExitCode main()
    {
        const window = Duration.ofMilliseconds(60000);
        const first = this.limits.take("key", 2, window);
        const second = this.limits.take("key", 2, window);
        const third = this.limits.take("key", 2, window);
        this.limits.reset("key");
        const fourth = this.limits.take("key", 2, window);
        this.console.writeLine(`admitted=${first == null} ${second == null} ${third == null} ${fourth == null}`);

        return ExitCode.success;
    }
}

SHARP;

const BINDING = <<<'SHARP'
namespace App;

import Sharp.Net.RateLimits;
import Sharp.Net.SystemRateLimits;

module
{
    singleton RateLimits = new SystemRateLimits();
}

SHARP;

$root = program_project('sharp-run-rate-limits', 'vendor', ['app/Commands.sharp' => LIMITED, 'app/Module.sharp' => BINDING]);
sharp_install($root);

[$output, $status] = sharp($root, 'run app/Commands.sharp');
$line = array_values(array_filter(explode("\n", $output), fn ($line) => str_starts_with($line, 'admitted=')));
echo $line[0] ?? $output, " (exit $status)\n";

remove_install($root);
remove_project($root);
?>
--EXPECT--
admitted=true true false true (exit 0)
