--TEST--
RateLimits.take refuses permit N+1 with a wait of at least a millisecond, a refused take spends nothing, a take of no permit spends none, and a reset admits again, on SystemRateLimits, RedisRateLimits and FakeRateLimits alike, and two RedisRateLimits on two connections share one count
--SKIPIF--
<?php if (!is_string(getenv('SHARP_TEST_REDIS'))) die('skip SHARP_TEST_REDIS names no Redis server'); ?>
--FILE--
<?php
require __DIR__ . '/sharp_run.inc';
require __DIR__ . '/vendor/autoload.php';

use Sharp\Data\RedisConnection;
use Sharp\Net\RedisRateLimits;
use Sharp\Time\Duration;

const LIMITS = <<<'SHARP'
namespace App;

import Sharp.IO.Console;
import Sharp.Net.RateLimits;
import Sharp.Net.RedisRateLimits;
import Sharp.Net.SystemRateLimits;
import Sharp.System.ExitCode;
import Sharp.Testing.FakeRateLimits;
import Sharp.Time.Duration;
import Sharp.Time.Instant;

public class Commands
{
    public Commands(
        private Console console,
        private SystemRateLimits system,
        private RedisRateLimits redis,
    ) {}

    public ExitCode main()
    {
        this.exercise("system", this.system);
        this.exercise("fake", new FakeRateLimits(Instant.ofEpochMilliseconds(1_000_000)));
        this.exercise("redis", this.redis);

        return ExitCode.success;
    }

    private void exercise(string store, RateLimits limits)
    {
        const window = Duration.ofMinutes(1);
        const refused = `${store}-refused`;
        const spent = `${store}-spent`;
        const looked = `${store}-looked`;
        const cleared = `${store}-cleared`;
        limits.reset(refused);
        limits.reset(spent);
        limits.reset(looked);
        limits.reset(cleared);

        const first = limits.take(refused, 2, window);
        const second = limits.take(refused, 2, window);
        const third = limits.take(refused, 2, window);
        const waited = third?.milliseconds ?? 0;
        this.console.writeLine(`${store}: permits 1, 2 and 3 of 2 admitted ${first == null} ${second == null} ${third == null}, the wait is from 1 ms to the window ${waited >= 1 && waited <= 60000}`);

        const a = limits.take(spent, 5, window, 3);
        const b = limits.take(spent, 5, window, 3);
        const c = limits.take(spent, 5, window, 2);
        const d = limits.take(spent, 5, window, 1);
        this.console.writeLine(`${store}: takes of 3, 3, 2 and 1 of 5 admitted ${a == null} ${b == null} ${c == null} ${d == null}`);

        const lookFirst = limits.take(looked, 1, window, 0);
        const takeOnly = limits.take(looked, 1, window);
        const lookLast = limits.take(looked, 1, window, 0);
        this.console.writeLine(`${store}: a look, a take and a look of 1 admitted ${lookFirst == null} ${takeOnly == null} ${lookLast == null}`);

        const before = limits.take(cleared, 1, window);
        const during = limits.take(cleared, 1, window);
        limits.reset(cleared);
        const after = limits.take(cleared, 1, window);
        this.console.writeLine(`${store}: a take, a take and a take after a reset admitted ${before == null} ${during == null} ${after == null}`);

        limits.reset(refused);
        limits.reset(spent);
        limits.reset(looked);
        limits.reset(cleared);
    }
}

SHARP;

const BINDINGS = <<<'SHARP'
namespace App;

import Sharp.Data.RedisConnection;
import Sharp.Net.RedisRateLimits;
import Sharp.Net.SystemRateLimits;

module
{
    singleton SystemRateLimits = new SystemRateLimits();
    singleton RedisRateLimits = new RedisRateLimits(new RedisConnection("REDIS_URL"));
}

SHARP;

$url = getenv('SHARP_TEST_REDIS');
$root = program_project('sharp-run-rate-limit-stores', 'vendor', [
    'app/Commands.sharp' => LIMITS,
    'app/Module.sharp' => str_replace('REDIS_URL', $url, BINDINGS),
]);
sharp_install($root);

[$output, $status] = sharp($root, 'run app/Commands.sharp');
$lines = array_values(array_filter(explode("\n", $output), fn ($line) => preg_match('/^(system|fake|redis): /', $line) === 1));
echo $lines === [] ? $output : implode("\n", $lines), "\n(exit $status)\n";

remove_install($root);
remove_project($root);

$first = new RedisRateLimits(new RedisConnection($url));
$second = new RedisRateLimits(new RedisConnection($url));
$minute = Duration::ofMinutes(1);
$show = fn (?Duration $wait) => $wait === null ? 'go' : 'wait';
$first->reset('shared');
$first->reset('shared-look');
echo 'two connections, permits 1, 2 and 3 of 2: ', $show($first->take('shared', 2, $minute)), ' ', $show($second->take('shared', 2, $minute)), ' ', $show($first->take('shared', 2, $minute)), "\n";
echo 'a look: ', $show($first->take('shared-look', 2, $minute, 0)), ', keys it holds: ', (new RedisConnection($url))->command(['EXISTS', 'sharp:rate:shared-look']), "\n";
$first->reset('shared');
?>
--EXPECT--
system: permits 1, 2 and 3 of 2 admitted true true false, the wait is from 1 ms to the window true
system: takes of 3, 3, 2 and 1 of 5 admitted true false true false
system: a look, a take and a look of 1 admitted true true false
system: a take, a take and a take after a reset admitted true false true
fake: permits 1, 2 and 3 of 2 admitted true true false, the wait is from 1 ms to the window true
fake: takes of 3, 3, 2 and 1 of 5 admitted true false true false
fake: a look, a take and a look of 1 admitted true true false
fake: a take, a take and a take after a reset admitted true false true
redis: permits 1, 2 and 3 of 2 admitted true true false, the wait is from 1 ms to the window true
redis: takes of 3, 3, 2 and 1 of 5 admitted true false true false
redis: a look, a take and a look of 1 admitted true true false
redis: a take, a take and a take after a reset admitted true false true
(exit 0)
two connections, permits 1, 2 and 3 of 2: go go wait
a look: go, keys it holds: 0
