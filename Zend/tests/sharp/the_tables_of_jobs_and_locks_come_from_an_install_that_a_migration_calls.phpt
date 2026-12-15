--TEST--
Jobs.enqueue, Jobs.work and Locks.run run no DDL: before Jobs.install and Locks.install made the tables, each throws an error that names the install, and after them a database role with no CREATE right enqueues, works a job and takes a lock
--EXTENSIONS--
pdo_sqlite
pcntl
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('jobs-install', [
    'app/Reports/Tick.sharp' => <<<'SHARP'
        namespace App.Reports;

        public event Tick();
        SHARP,
    'app/Reports/Log.sharp' => <<<'SHARP'
        namespace App.Reports;

        public class Log
        {
            public static List<string> lines { get; set; } = [];
        }
        SHARP,
    'app/Reports/Reporter.sharp' => <<<'SHARP'
        namespace App.Reports;

        public class Reporter
        {
            public void report(Tick e) on Tick
            {
                Log.lines.add("tick");
            }
        }
        SHARP,
]);

function done(mixed $value): Generator
{
    return $value;
    yield;
}

// A clock whose sleep ends the worker: the worker sleeps only when no job is due, so one `work` call runs what is due.
final class IdleClock extends Sharp\Testing\FakeClock
{
    public function sleep(Sharp\Time\Duration $duration): Generator
    {
        throw new LogicException('the worker found no job due');
        yield;
    }
}

// What `$runtime`, the database role the app runs as, does before and after `$owner`, the role a migration runs as,
// installs the tables.
function exercise(Sharp\Data\Database $owner, Sharp\Data\Database $runtime, Closure $grant): array
{
    App\Reports\Log::$lines = [];
    $clock = new IdleClock(new Sharp\Time\Instant(1_000_000));
    $jobs = new Sharp\Jobs\Jobs($runtime, $clock, new Sharp\Testing\FakeConsole(), new Sharp\Testing\FakeRandom(1));
    $locks = new Sharp\Data\Locks($runtime, $clock, new Sharp\Testing\FakeRandom(1));
    $calls = [
        'enqueue' => fn () => $jobs->enqueue(new App\Reports\Tick()),
        'work' => fn () => $jobs->work(new Sharp\Jobs\WorkOptions()),
        'lock' => fn () => $locks->run('report', Sharp\Time\Duration::ofSeconds(30), fn () => done('ran')),
    ];
    $lines = [];
    foreach ($calls as $label => $call) {
        try {
            Sharp\Internal\drive($call());
            $lines[] = "$label before the install: ran";
        } catch (RuntimeException $e) {
            $lines[] = "$label before the install: " . $e->getMessage();
        }
    }

    Sharp\Internal\drive(Sharp\Jobs\Jobs::install($owner));
    Sharp\Internal\drive(Sharp\Jobs\Jobs::install($owner));
    Sharp\Internal\drive(Sharp\Data\Locks::install($owner));
    $grant();

    Sharp\Internal\drive($jobs->enqueue(new App\Reports\Tick()));
    $lines[] = 'stored: ' . Sharp\Internal\drive($owner->scalar('SELECT COUNT(*) FROM sharp_jobs'));
    try {
        Sharp\Internal\drive($jobs->work(new Sharp\Jobs\WorkOptions()));
    } catch (LogicException $e) {
        $lines[] = 'worked: ' . count(App\Reports\Log::$lines) . ' job, then ' . $e->getMessage();
    }
    $lines[] = 'lock: ' . Sharp\Internal\drive($locks->run('report', Sharp\Time\Duration::ofSeconds(30), fn () => done('ran')));

    return $lines;
}

$runs = [];
$sqlite = new Sharp\Data\SystemSqliteDatabase(':memory:');
$runs['sqlite'] = exercise($sqlite, $sqlite, fn () => null);

// On PostgreSQL, when the environment names it as "connection|user|password": the app runs as a role that has no
// CREATE on the schema `public`, and the tables belong to the role of the migration.
if (is_string($named = getenv('SHARP_TEST_POSTGRES'))) {
    [$connection, $user, $password] = explode('|', $named);
    $owner = new Sharp\Data\SystemPostgresDatabase($connection, $user, $password);
    if (Sharp\Internal\drive($owner->scalar("SELECT COUNT(*) FROM pg_roles WHERE rolname = 'sharp_runtime'")) > 0) {
        Sharp\Internal\drive($owner->execute('DROP OWNED BY sharp_runtime'));
        Sharp\Internal\drive($owner->execute('DROP ROLE sharp_runtime'));
    }
    foreach (['sharp_jobs', 'sharp_scheduled', 'sharp_locks'] as $table) {
        Sharp\Internal\drive($owner->execute("DROP TABLE IF EXISTS $table"));
    }
    Sharp\Internal\drive($owner->execute("CREATE ROLE sharp_runtime LOGIN PASSWORD 'runtime'"));
    Sharp\Internal\drive($owner->execute('GRANT USAGE ON SCHEMA public TO sharp_runtime'));
    Sharp\Internal\drive($owner->execute('REVOKE CREATE ON SCHEMA public FROM sharp_runtime'));
    $runtime = new Sharp\Data\SystemPostgresDatabase($connection, 'sharp_runtime', 'runtime');
    $runs['postgres'] = exercise($owner, $runtime, function () use ($owner) {
        Sharp\Internal\drive($owner->execute('GRANT SELECT, INSERT, UPDATE, DELETE ON sharp_jobs, sharp_scheduled, sharp_locks TO sharp_runtime'));
        Sharp\Internal\drive($owner->execute('GRANT USAGE, SELECT ON ALL SEQUENCES IN SCHEMA public TO sharp_runtime'));
    });
}
foreach (array_unique(array_map('json_encode', $runs)) as $lines) {
    echo implode("\n", json_decode($lines)), "\n";
}
echo 'databases agree: ', count(array_unique(array_map('json_encode', $runs))) === 1 ? 'yes' : 'no', "\n";
remove_project($root);
?>
--EXPECT--
enqueue before the install: Jobs: the table sharp_jobs does not exist. Call Jobs.install(database) from a migration in app/Migrations/.
work before the install: Jobs: the table sharp_jobs does not exist. Call Jobs.install(database) from a migration in app/Migrations/.
lock before the install: Locks: the table sharp_locks does not exist. Call Locks.install(database) from a migration in app/Migrations/.
stored: 1
worked: 1 job, then the worker found no job due
lock: ran
databases agree: yes
