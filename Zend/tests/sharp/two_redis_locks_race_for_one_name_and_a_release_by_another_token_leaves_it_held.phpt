--TEST--
Two RedisLocks on two connections race for one name: one takes it and the other gets LockTakenError, a release by a token that does not hold the lock leaves it held, and the lock is free once its run ends
--SKIPIF--
<?php if (!is_string(getenv('SHARP_TEST_REDIS'))) die('skip SHARP_TEST_REDIS names no Redis server'); ?>
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

use Sharp\Data\RedisConnection;
use Sharp\Data\RedisLocks;
use Sharp\Time\Duration;

function done(mixed $value): Generator
{
    return $value;
    yield;
}

$url = getenv('SHARP_TEST_REDIS');
$clock = new Sharp\Testing\FakeClock(new Sharp\Time\Instant(1_000_000));
$first = new RedisLocks(new RedisConnection($url), $clock, new Sharp\Testing\FakeRandom(1));
$second = new RedisLocks(new RedisConnection($url), $clock, new Sharp\Testing\FakeRandom(2));
$hold = Duration::ofSeconds(30);
$release = fn (RedisLocks $locks, string $name, string $owner) => Sharp\Internal\drive((fn () => $this->release($name, $owner))->call($locks));

$inside = Sharp\Internal\drive($first->run('report', $hold, function () use ($second, $hold, $release): Generator {
    try {
        yield from $second->run('report', $hold, fn () => done('second'));
    } catch (Sharp\Data\LockTakenError $e) {
        echo 'second: ', $e->getMessage(), "\n";
    }
    $release($second, 'report', 'not-the-holder');
    try {
        yield from $second->run('report', $hold, fn () => done('second'));
    } catch (Sharp\Data\LockTakenError $e) {
        echo 'after a release by another token: ', $e->getMessage(), "\n";
    }

    return 'first';
}));
echo 'first ran: ', $inside, "\n";
echo 'second after the release: ', Sharp\Internal\drive($second->run('report', $hold, fn () => done('second'))), "\n";
?>
--EXPECT--
second: The lock "report" is held by another run.
after a release by another token: The lock "report" is held by another run.
first ran: first
second after the release: second
