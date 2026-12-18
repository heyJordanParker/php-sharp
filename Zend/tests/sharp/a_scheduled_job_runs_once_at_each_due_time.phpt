--TEST--
A job that Jobs.schedule declares is enqueued by Jobs.work once at each due time of its cron expression, however many workers share the database, and once for the latest due time when the worker was away through several, and a second schedule of one name throws ValueError
--EXTENSIONS--
pdo_sqlite
pcntl
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/install_tables.inc';

$root = container_project('jobs-schedule', [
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

// A clock whose sleep ends the worker: the worker sleeps only when no job is due, so one `work` call is one poll.
final class IdleClock extends Sharp\Testing\FakeClock
{
    public function sleep(Sharp\Time\Duration $duration): Generator
    {
        throw new RuntimeException('the worker found no job due');
        yield;
    }

    public function moveTo(string $instant): void
    {
        $this->advance(Sharp\Time\Duration::ofSeconds(Sharp\Time\Instant::parse($instant)->unwrap()->epochSeconds - $this->now()->epochSeconds));
    }
}

function poll(Sharp\Jobs\Jobs $jobs): void
{
    try {
        Sharp\Internal\drive($jobs->work(new Sharp\Jobs\WorkOptions()));
    } catch (RuntimeException $e) {
    }
}

function report(string $label, Sharp\Data\SystemSqliteDatabase $database): void
{
    echo $label, ': ran ', count(App\Reports\Log::$lines), ', rows ', Sharp\Internal\drive($database->scalar('SELECT COUNT(*) FROM sharp_scheduled')), "\n";
}

$database = new Sharp\Data\SystemSqliteDatabase(':memory:');
install_tables($database, jobs: true, locks: false);
$clock = new IdleClock(Sharp\Time\Instant::parse('2026-12-12T00:00:00Z')->unwrap());
$first = new Sharp\Jobs\Jobs($database, $clock, new Sharp\Testing\FakeConsole(), new Sharp\Testing\FakeRandom(1));
$second = new Sharp\Jobs\Jobs($database, $clock, new Sharp\Testing\FakeConsole(), new Sharp\Testing\FakeRandom(1));
foreach ([$first, $second] as $jobs) {
    $jobs->schedule('every5', new App\Reports\Tick(), Sharp\Jobs\Cron::parse('*/5 * * * *')->unwrap());
}

$clock->moveTo('2026-12-12T00:04:59Z');
poll($first);
poll($second);
report('00:04:59', $database);

$clock->moveTo('2026-12-12T00:05:00Z');
poll($first);
poll($second);
poll($first);
report('00:05:00', $database);

$clock->moveTo('2026-12-12T00:31:00Z');
poll($second);
poll($first);
report('00:31:00', $database);
echo 'latest due: ', Sharp\Time\Instant::ofEpochMilliseconds(Sharp\Internal\drive($database->scalar('SELECT MAX(due_at) FROM sharp_scheduled')) * 1000)->toString(), "\n";

try {
    $first->schedule('every5', new App\Reports\Tick(), Sharp\Jobs\Cron::parse('0 * * * *')->unwrap());
} catch (ValueError $e) {
    echo get_class($e), ': ', $e->getMessage(), "\n";
}
remove_project($root);
?>
--EXPECT--
00:04:59: ran 0, rows 0
00:05:00: ran 1, rows 1
00:31:00: ran 2, rows 1
latest due: 2026-12-12T00:30:00Z
Sharp\ArgumentException: Jobs.schedule: "every5" is scheduled already
