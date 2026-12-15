--TEST--
Jobs.enqueue stores an event whose payload is over 65,535 bytes, on SQLite, PostgreSQL and MySQL alike, and the worker reads it back whole
--EXTENSIONS--
pdo_sqlite
pcntl
--CONFLICTS--
database
--FILE--
<?php
require __DIR__ . '/test_database.inc';
require __DIR__ . '/Container.inc';
require __DIR__ . '/install_tables.inc';

$root = container_project('jobs-large-payload', [
    'app/Reports/Report.sharp' => <<<'SHARP'
        namespace App.Reports;

        public event Report(int id, string body);
        SHARP,
    'app/Reports/Log.sharp' => <<<'SHARP'
        namespace App.Reports;

        public class Log
        {
            public static string body { get; set; } = "";
        }
        SHARP,
    'app/Reports/Reader.sharp' => <<<'SHARP'
        namespace App.Reports;

        public class Reader
        {
            public void read(Report e) on Report
            {
                Log.body = e.body;
            }
        }
        SHARP,
]);

// A clock whose sleep ends the worker: the worker sleeps only when no job is due.
final class IdleClock extends Sharp\Testing\FakeClock
{
    public function sleep(Sharp\Time\Duration $duration): Generator
    {
        throw new LogicException('the worker found no job due');
        yield;
    }
}

$databases = ['sqlite' => new Sharp\Data\SystemSqliteDatabase(':memory:')];
if (is_string($named = getenv('SHARP_TEST_POSTGRES'))) {
    [$connection, $user, $password] = test_database($named, 'postgres');
    $databases['postgres'] = new Sharp\Data\SystemPostgresDatabase($connection, $user, $password);
}
if (is_string($named = getenv('SHARP_TEST_MYSQL'))) {
    [$connection, $user, $password] = test_database($named, 'mysql');
    $databases['mysql'] = new Sharp\Data\SystemMySqlDatabase($connection, $user, $password);
}

$body = str_repeat('0123456789', 7000);
$runs = [];
foreach ($databases as $provider => $database) {
    Sharp\Internal\drive($database->execute('DROP TABLE IF EXISTS sharp_jobs'));
    Sharp\Internal\drive($database->execute('DROP TABLE IF EXISTS sharp_scheduled'));
    install_tables($database, jobs: true, locks: false);
    App\Reports\Log::$body = '';
    $jobs = new Sharp\Jobs\Jobs($database, new IdleClock(new Sharp\Time\Instant(1_000_000)), new Sharp\Testing\FakeConsole(), new Sharp\Testing\FakeRandom(1));
    Sharp\Internal\drive($jobs->enqueue(new App\Reports\Report(1, $body)));
    try {
        Sharp\Internal\drive($jobs->work(new Sharp\Jobs\WorkOptions()));
    } catch (LogicException $e) {
    }
    $runs[$provider] = 'the listener read ' . strlen(App\Reports\Log::$body) . ' bytes, whole: ' . (App\Reports\Log::$body === $body ? 'yes' : 'no');
}
echo implode("\n", array_unique($runs)), "\n";
echo 'databases agree: ', count(array_unique($runs)) === 1 ? 'yes' : 'no', "\n";
remove_project($root);
?>
--EXPECT--
the listener read 70000 bytes, whole: yes
databases agree: yes
