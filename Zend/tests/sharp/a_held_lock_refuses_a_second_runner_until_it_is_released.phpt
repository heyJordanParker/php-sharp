--TEST--
Locks.run takes a named lock for its body, refuses a second run of the name with LockTakenError until it is released, releases it when the body throws, and keeps trying until its wait passes
--EXTENSIONS--
pdo_sqlite
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/test_database.inc';
require __DIR__ . '/vendor/autoload.php';
require __DIR__ . '/install_tables.inc';

use Sharp\Time\Duration;

function done(mixed $value): Generator
{
    return $value;
    yield;
}

// The databases the cases run on: SQLite always, and PostgreSQL and MySQL when the environment names them as
// "connection|user|password", as `SystemPostgresDatabase` and `SystemMySqlDatabase` take them.
$providers = ['sqlite' => new Sharp\Data\SystemSqliteDatabase(':memory:')];
if (is_string($named = getenv('SHARP_TEST_POSTGRES'))) {
    [$connection, $user, $password] = test_database($named, 'postgres');
    $providers['postgres'] = new Sharp\Data\SystemPostgresDatabase($connection, $user, $password);
}
if (is_string($named = getenv('SHARP_TEST_MYSQL'))) {
    [$connection, $user, $password] = test_database($named, 'mysql');
    $providers['mysql'] = new Sharp\Data\SystemMySqlDatabase($connection, $user, $password);
}

foreach ($providers as $provider => $database) {
    Sharp\Internal\drive($database->execute('DROP TABLE IF EXISTS sharp_locks'));
    install_tables($database, jobs: false, locks: true);
    $clock = new Sharp\Testing\FakeClock(new Sharp\Time\Instant(1_000_000));
    $locks = new Sharp\Data\DatabaseLocks($database, $clock, new Sharp\Testing\FakeRandom(1));
    $hold = Duration::ofSeconds(30);

    $inside = Sharp\Internal\drive($locks->run('report', $hold, function () use ($locks, $hold): Generator {
        try {
            yield from $locks->run('report', $hold, fn () => done('second'));
        } catch (Sharp\Data\LockTakenError $e) {
            return $e->getMessage();
        }

        return 'no error';
    }));
    $lines[$provider][] = "inside: $inside";
    $lines[$provider][] = 'after: ' . Sharp\Internal\drive($locks->run('report', $hold, fn () => done('taken again')));
    $lines[$provider][] = 'rows after: ' . Sharp\Internal\drive($database->scalar('SELECT COUNT(*) FROM sharp_locks'));

    try {
        Sharp\Internal\drive($locks->run('report', $hold, function () { throw new RuntimeException('body failed'); yield; }));
    } catch (RuntimeException $e) {
        $lines[$provider][] = 'threw: ' . $e->getMessage() . ', rows: ' . Sharp\Internal\drive($database->scalar('SELECT COUNT(*) FROM sharp_locks'));
    }

    $other = Sharp\Internal\drive($locks->run('other', $hold, fn () => $locks->run('report', $hold, fn () => done('a different name'))));
    $lines[$provider][] = "other name: $other";

    $waited = Sharp\Internal\drive($locks->run('report', $hold, function () use ($locks, $clock, $hold): Generator {
        $before = $clock->now()->epochSeconds;
        try {
            yield from $locks->run('report', $hold, fn () => done('second'), Duration::ofSeconds(2));
        } catch (Sharp\Data\LockTakenError $e) {
            return 'gave up after ' . ($clock->now()->epochSeconds - $before) . ' s';
        }

        return 'no error';
    }));
    $lines[$provider][] = "wait: $waited";
}
echo implode("\n", $lines['sqlite']), "\n";
echo 'each database gives the same: ', count(array_unique(array_map(fn (array $own) => implode("\n", $own), $lines))) === 1 ? 'yes' : 'no', "\n";
?>
--EXPECT--
inside: The lock "report" is held by another run.
after: taken again
rows after: 0
threw: body failed, rows: 0
other name: a different name
wait: gave up after 2 s
each database gives the same: yes
