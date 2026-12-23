--TEST--
Jobs.work works out a schedule's next due time once, so a poll before that time reads nothing of the schedule
--EXTENSIONS--
pdo_sqlite
pcntl
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/install_tables.inc';

$root = container_project('jobs-next-due', [
    'app/Reports/Tick.sharp' => <<<'SHARP'
        namespace App.Reports;

        public event Tick();
        SHARP,
]);

// A clock whose sleep ends the worker, so one `work` call is one poll.
final class IdleClock extends Sharp\Testing\FakeClock
{
    public function sleep(Sharp\Time\Duration $duration): Generator
    {
        throw new RuntimeException('the worker found no job due');
        yield;
    }
}

function poll(Sharp\Jobs\Jobs $jobs): void
{
    try {
        Sharp\Internal\drive($jobs->work(new Sharp\Jobs\WorkOptions()));
    } catch (Exception $e) {
        echo $e->getMessage(), "\n";
    }
}

$database = new Sharp\Data\SystemSqliteDatabase(':memory:');
install_tables($database, jobs: true, locks: false);
$clock = new IdleClock(Sharp\Time\Instant::parse('2026-12-12T00:00:00Z')->unwrap());
$jobs = new Sharp\Jobs\Jobs($database, $clock, new Sharp\Testing\FakeConsole(), new Sharp\Testing\FakeRandom(1));
$jobs->schedule('hourly', new App\Reports\Tick(), Sharp\Jobs\Cron::parse('0 * * * *')->unwrap());

poll($jobs);
Sharp\Internal\drive($database->execute('DROP TABLE sharp_scheduled'));
poll($jobs);
remove_project($root);
?>
--EXPECT--
the worker found no job due
the worker found no job due
