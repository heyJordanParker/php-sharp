--TEST--
Jobs.continueWith stores a job that runs only after the job it follows succeeds: a chain runs in order, stops at its first failed job, a continuation of a job that already succeeded runs, and a table made before parent_id existed gains the column
--EXTENSIONS--
pdo_sqlite
pcntl
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('jobs-continuations', [
    'app/Chain/A.sharp' => "namespace App.Chain;\n\npublic event A();\n",
    'app/Chain/B.sharp' => "namespace App.Chain;\n\nimport Sharp.Jobs.AutomaticRetry;\n\n[AutomaticRetry(attempts: 1)]\npublic event B();\n",
    'app/Chain/C.sharp' => "namespace App.Chain;\n\npublic event C();\n",
    'app/Chain/Log.sharp' => "namespace App.Chain;\n\npublic class Log\n{\n    public static List<string> lines { get; set; } = [];\n    public static bool failB { get; set; } = false;\n}\n",
    'app/Chain/Steps.sharp' => <<<'SHARP'
        namespace App.Chain;

        import RuntimeException;

        public class Steps
        {
            public void a(A e) on A
            {
                Log.lines.add("A");
            }

            public void b(B e) on B
            {
                if (Log.failB) {
                    throw new RuntimeException("B failed");
                }
                Log.lines.add("B");
            }

            public void c(C e) on C
            {
                Log.lines.add("C");
            }
        }
        SHARP,
]);

// A clock whose sleep ends the worker: the worker sleeps only when no job is due.
final class IdleClock extends Sharp\Testing\FakeClock
{
    public function sleep(Sharp\Time\Duration $duration): Generator
    {
        throw new RuntimeException('the worker found no job due');
        yield;
    }
}

function drain(Sharp\Jobs\Jobs $jobs): string
{
    App\Chain\Log::$lines = [];
    try {
        Sharp\Internal\drive($jobs->work(new Sharp\Jobs\WorkOptions()));
    } catch (RuntimeException $e) {
    }

    return implode(' ', App\Chain\Log::$lines);
}

function chain(): array
{
    $database = new Sharp\Data\SystemSqliteDatabase(':memory:');
    Sharp\Internal\drive(Sharp\Jobs\Jobs::install($database));
    $jobs = new Sharp\Jobs\Jobs($database, new IdleClock(new Sharp\Time\Instant(1_000_000)), new Sharp\Testing\FakeConsole(), new Sharp\Testing\FakeRandom(1));
    $a = Sharp\Internal\drive($jobs->enqueue(new App\Chain\A()));
    $b = Sharp\Internal\drive($jobs->continueWith(new App\Chain\B(), $a));
    Sharp\Internal\drive($jobs->continueWith(new App\Chain\C(), $b));

    return [$database, $jobs];
}

[$database, $jobs] = chain();
echo 'chain: ', drain($jobs), "\n";

App\Chain\Log::$failB = true;
[$database, $jobs] = chain();
echo 'B throws: ', drain($jobs), "\n";
foreach (Sharp\Internal\drive($database->query('SELECT event, state FROM sharp_jobs ORDER BY id')) as $row) {
    echo "  {$row['event']} {$row['state']}\n";
}
App\Chain\Log::$failB = false;

$database = new Sharp\Data\SystemSqliteDatabase(':memory:');
Sharp\Internal\drive(Sharp\Jobs\Jobs::install($database));
$jobs = new Sharp\Jobs\Jobs($database, new IdleClock(new Sharp\Time\Instant(1_000_000)), new Sharp\Testing\FakeConsole(), new Sharp\Testing\FakeRandom(1));
$a = Sharp\Internal\drive($jobs->enqueue(new App\Chain\A()));
echo 'A alone: ', drain($jobs), "\n";
Sharp\Internal\drive($jobs->continueWith(new App\Chain\C(), $a));
echo 'after A succeeded, C is ', Sharp\Internal\drive($database->scalar('SELECT state FROM sharp_jobs')), ': ', drain($jobs), "\n";

// A table made before parent_id existed, with a queued row in it.
$database = new Sharp\Data\SystemSqliteDatabase(':memory:');
Sharp\Internal\drive($database->execute('CREATE TABLE sharp_jobs (id INTEGER PRIMARY KEY AUTOINCREMENT, event TEXT NOT NULL, payload TEXT NOT NULL, run_at BIGINT NOT NULL, attempts INTEGER NOT NULL DEFAULT 0, state TEXT NOT NULL, taken_at BIGINT, error TEXT)'));
Sharp\Internal\drive($database->execute("INSERT INTO sharp_jobs (event, payload, run_at, attempts, state) VALUES ('App.Chain.A', '{}', 0, 0, 'queued')"));
Sharp\Internal\drive(Sharp\Jobs\Jobs::install($database));
$jobs = new Sharp\Jobs\Jobs($database, new IdleClock(new Sharp\Time\Instant(1_000_000)), new Sharp\Testing\FakeConsole(), new Sharp\Testing\FakeRandom(1));
$a = Sharp\Internal\drive($jobs->enqueue(new App\Chain\A()));
Sharp\Internal\drive($jobs->continueWith(new App\Chain\C(), $a));
echo 'an old table: ', drain($jobs), "\n";

// The same chain on PostgreSQL and MySQL when the environment names them as "connection|user|password".
$connections = [];
if (is_string($named = getenv('SHARP_TEST_POSTGRES'))) {
    [$connection, $user, $password] = explode('|', $named);
    $connections['postgres'] = fn () => new Sharp\Data\SystemPostgresDatabase($connection, $user, $password);
}
if (is_string($named = getenv('SHARP_TEST_MYSQL'))) {
    [$connection, $user, $password] = explode('|', $named);
    $connections['mysql'] = fn () => new Sharp\Data\SystemMySqlDatabase($connection, $user, $password);
}
$agree = ['A B C, and with B failing, A and C awaiting'];
foreach ($connections as $provider => $connect) {
    Sharp\Internal\drive($connect()->execute('DROP TABLE IF EXISTS sharp_jobs'));
    Sharp\Internal\drive(Sharp\Jobs\Jobs::install($connect()));
    $jobs = new Sharp\Jobs\Jobs($connect(), new IdleClock(new Sharp\Time\Instant(1_000_000)), new Sharp\Testing\FakeConsole(), new Sharp\Testing\FakeRandom(1));
    $a = Sharp\Internal\drive($jobs->enqueue(new App\Chain\A()));
    $b = Sharp\Internal\drive($jobs->continueWith(new App\Chain\B(), $a));
    Sharp\Internal\drive($jobs->continueWith(new App\Chain\C(), $b));
    $ran = drain($jobs);
    App\Chain\Log::$failB = true;
    Sharp\Internal\drive($connect()->execute('DROP TABLE sharp_jobs'));
    Sharp\Internal\drive(Sharp\Jobs\Jobs::install($connect()));
    $jobs = new Sharp\Jobs\Jobs($connect(), new IdleClock(new Sharp\Time\Instant(1_000_000)), new Sharp\Testing\FakeConsole(), new Sharp\Testing\FakeRandom(1));
    $a = Sharp\Internal\drive($jobs->enqueue(new App\Chain\A()));
    $b = Sharp\Internal\drive($jobs->continueWith(new App\Chain\B(), $a));
    Sharp\Internal\drive($jobs->continueWith(new App\Chain\C(), $b));
    $failed = drain($jobs);
    $stateOfC = Sharp\Internal\drive($connect()->scalar("SELECT state FROM sharp_jobs WHERE event = 'App.Chain.C'"));
    $agree[] = "$ran, and with B failing, $failed and C $stateOfC";
    App\Chain\Log::$failB = false;
}
echo 'every database: ', implode(' | ', array_unique(str_replace(['A B C, and with B failing, A and C awaiting'], 'same', $agree))), "\n";
remove_project($root);
?>
--EXPECT--
chain: A B C
B throws: A
  App.Chain.B failed
  App.Chain.C awaiting
A alone: A
after A succeeded, C is queued: C
an old table: A A C
every database: same
