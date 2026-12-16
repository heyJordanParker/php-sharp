--TEST--
A schedule that runs every minute keeps one row in sharp_scheduled, its last claimed due time, and a table that piled up 100 rows for a schedule holds 1 after the schedule's next claim
--EXTENSIONS--
pdo_sqlite
pcntl
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/install_tables.inc';

$root = container_project('jobs-schedule-rows', [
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

// A clock whose sleep ends the worker: the worker sleeps only when no job is due, so one `work` call is one round.
final class IdleClock extends Sharp\Testing\FakeClock
{
    public function sleep(Sharp\Time\Duration $duration): Generator
    {
        throw new RuntimeException('the worker found no job due');
        yield;
    }
}

function workOnce(Sharp\Jobs\Jobs $jobs): void
{
    try {
        Sharp\Internal\drive($jobs->work(new Sharp\Jobs\WorkOptions()));
    } catch (RuntimeException $e) {
    }
}

function rows(Sharp\Data\SystemSqliteDatabase $database, string $name): int
{
    return Sharp\Internal\drive($database->scalar('SELECT COUNT(*) FROM sharp_scheduled WHERE name = ?', [$name]));
}

$database = new Sharp\Data\SystemSqliteDatabase(':memory:');
install_tables($database, jobs: true, locks: false);
$clock = new IdleClock(Sharp\Time\Instant::parse('2026-12-12T00:00:00Z')->unwrap());
$jobs = new Sharp\Jobs\Jobs($database, $clock, new Sharp\Testing\FakeConsole(), new Sharp\Testing\FakeRandom(1));
$jobs->schedule('every-minute', new App\Reports\Tick(), Sharp\Jobs\Cron::parse('* * * * *')->unwrap());
workOnce($jobs);

for ($minute = 1; $minute <= 5; $minute++) {
    $clock->advance(Sharp\Time\Duration::ofSeconds(60));
    workOnce($jobs);
}
echo 'after 5 due times: ran ', count(App\Reports\Log::$lines), ', rows ', rows($database, 'every-minute'), "\n";

// The rows a schedule piled up before this release: the 100 minutes before the clock's minute, and one of another schedule.
$now = $clock->now()->epochSeconds;
for ($minute = 1; $minute <= 100; $minute++) {
    Sharp\Internal\drive($database->execute('INSERT INTO sharp_scheduled (name, due_at) VALUES (?, ?)', ['piled-up', $now - $minute * 60]));
}
Sharp\Internal\drive($database->execute('INSERT INTO sharp_scheduled (name, due_at) VALUES (?, ?)', ['other', $now - 60]));
echo 'piled up: rows ', rows($database, 'piled-up'), "\n";
$jobs->schedule('piled-up', new App\Reports\Tick(), Sharp\Jobs\Cron::parse('* * * * *')->unwrap());
$clock->advance(Sharp\Time\Duration::ofSeconds(60));
workOnce($jobs);
echo 'after its next claim: rows ', rows($database, 'piled-up'), ', other schedule rows ', rows($database, 'other'), "\n";
remove_project($root);
?>
--EXPECT--
after 5 due times: ran 5, rows 1
piled up: rows 100
after its next claim: rows 1, other schedule rows 1
