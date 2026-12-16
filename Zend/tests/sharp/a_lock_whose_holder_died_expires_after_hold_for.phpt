--TEST--
A lock row whose holder died stays taken until its holdFor has passed, and the next Locks.run takes the lock once it has
--EXTENSIONS--
pdo_sqlite
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';
require __DIR__ . '/install_tables.inc';

use Sharp\Time\Duration;

function done(mixed $value): Generator
{
    return $value;
    yield;
}

$database = new Sharp\Data\SystemSqliteDatabase(':memory:');
install_tables($database, jobs: false, locks: true);
$clock = new Sharp\Testing\FakeClock(new Sharp\Time\Instant(1_000_000));
$locks = new Sharp\Data\SystemLocks($database, $clock, new Sharp\Testing\FakeRandom(1));
$hold = Duration::ofSeconds(30);

Sharp\Internal\drive($locks->run('report', $hold, fn () => done(null)));
Sharp\Internal\drive($database->execute('INSERT INTO sharp_locks (name, owner, expires_at) VALUES (?, ?, ?)', ['report', 'a dead worker', 1_000_030]));

foreach ([29, 1, 1] as $seconds) {
    $clock->advance(Duration::ofSeconds($seconds));
    try {
        $outcome = Sharp\Internal\drive($locks->run('report', $hold, fn () => done('taken')));
    } catch (Sharp\Data\LockTakenError $e) {
        $outcome = 'held by the dead worker';
    }
    echo $clock->now()->epochSeconds - 1_000_000, " s: $outcome\n";
}
?>
--EXPECT--
29 s: held by the dead worker
30 s: taken
31 s: taken
