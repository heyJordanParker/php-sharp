--TEST--
A job whose event class writes AutomaticRetry fails after its own attempts, with its own delays between them, the last repeating
--EXTENSIONS--
pdo_sqlite
pcntl
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/install_tables.inc';

$root = container_project('jobs-retry', [
    'app/Billing/InvoiceDue.sharp' => <<<'SHARP'
        namespace App.Billing;

        import Sharp.Jobs.AutomaticRetry;

        [AutomaticRetry(attempts: 3, delays: [5])]
        public event InvoiceDue(int orderId);
        SHARP,
    'app/Billing/Log.sharp' => <<<'SHARP'
        namespace App.Billing;

        public class Log
        {
            public static List<string> lines { get; set; } = [];
        }
        SHARP,
    'app/Billing/Courier.sharp' => <<<'SHARP'
        namespace App.Billing;

        public class Courier
        {
            public void book(InvoiceDue e) on InvoiceDue
            {
                Log.lines.add(`booked ${e.orderId}`);

                throw new IOException(`no courier for ${e.orderId}`);
            }
        }
        SHARP,
]);

// A clock that moves to the time the next job is due when the worker sleeps, and ends the worker once a job is failed.
// Before it moves, it notes the delay the worker gave the job it just ran again.
final class WatchedClock extends Sharp\Testing\FakeClock
{
    public array $notes = [];
    private int $seen = 0;

    public function __construct(private Sharp\Data\SystemSqliteDatabase $database)
    {
        parent::__construct(new Sharp\Time\Instant(1_000_000));
    }

    public function sleep(Sharp\Time\Duration $duration): Generator
    {
        $row = Sharp\Internal\drive($this->database->query('SELECT attempts, state, run_at FROM sharp_jobs'))[0];
        $now = $this->now()->epochSeconds;
        if ($row['attempts'] !== $this->seen) {
            $this->seen = $row['attempts'];
            $this->notes[] = $row['state'] === 'queued'
                ? "attempt {$row['attempts']}: queued, " . ($row['run_at'] - $now) . ' s later'
                : "attempt {$row['attempts']}: {$row['state']}";
        }
        if ($row['state'] === 'failed') {
            throw new RuntimeException('the job failed');
        }
        $this->advance(new Sharp\Time\Duration(max(0, $row['run_at'] - $now) * 1_000_000_000));
        return;
        yield;
    }
}

$database = new Sharp\Data\SystemSqliteDatabase(':memory:');
install_tables($database, jobs: true, locks: false);
$clock = new WatchedClock($database);
$console = new Sharp\Testing\FakeConsole();
$jobs = new Sharp\Jobs\Jobs($database, $clock, $console, new Sharp\Testing\FakeRandom(1));

Sharp\Internal\drive($jobs->enqueue(new App\Billing\InvoiceDue(7)));
try {
    Sharp\Internal\drive($jobs->work(new Sharp\Jobs\WorkOptions()));
} catch (RuntimeException $e) {
    echo $e->getMessage(), "\n";
}
echo implode("\n", $clock->notes), "\n";
echo 'listener ran: ', count(App\Billing\Log::$lines), " times\n";
$row = Sharp\Internal\drive($database->query('SELECT state, attempts, error FROM sharp_jobs'))[0];
echo "row: {$row['state']} after {$row['attempts']} attempts, {$row['error']}\n";
$errors = $console->writtenErrors;
echo 'console: ', count($errors), " lines, the last: ", trim(end($errors)), "\n";
remove_project($root);
?>
--EXPECT--
the job failed
attempt 1: queued, 5 s later
attempt 2: queued, 5 s later
attempt 3: failed
listener ran: 3 times
row: failed after 3 attempts, Sharp.IOException: no courier for 7
console: 3 lines, the last: Jobs: App.Billing.InvoiceDue (job 1) failed attempt 3 of 3: Sharp.IOException: no courier for 7
