--TEST--
Jobs.work returns after the job in hand once SIGTERM arrives, takes a running row back only after 1800 seconds, and runs a job of AutomaticRetry(attempts: 0) once
--EXTENSIONS--
pcntl
posix
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/install_tables.inc';

use function Sharp\Internal\drive;

$root = container_project('jobs-stop', [
    'app/Billing/Stop.sharp' => "namespace App.Billing;\n\npublic event Stop(int orderId);\n",
    'app/Billing/Once.sharp' => "namespace App.Billing;\n\nimport Sharp.Jobs.AutomaticRetry;\n\n[AutomaticRetry(attempts: 0)]\npublic event Once();\n",
    'app/Billing/Courier.sharp' => <<<'SHARP'
        namespace App.Billing;

        public class Courier
        {
            public static List<int> booked { get; set; } = [];

            public static Function<void()>? stop { get; set; } = null;

            public void book(Stop e) on Stop
            {
                Courier.booked.add(e.orderId);
                if (Courier.stop is Function<void()> stop) {
                    stop();
                }
            }

            public void fail(Once e) on Once
            {
                if (Courier.stop is Function<void()> stop) {
                    stop();
                }

                throw new IOException("no courier");
            }
        }
        SHARP,
]);

final class IdleClock extends Sharp\Testing\FakeClock
{
    public function sleep(Sharp\Time\Duration $duration): Generator
    {
        throw new RuntimeException('the worker found no job due');
        yield;
    }
}

App\Billing\Courier::$stop = fn () => posix_kill(getmypid(), SIGTERM);

$database = new Sharp\Data\SystemSqliteDatabase(':memory:');
install_tables($database, jobs: true, locks: false);
$jobs = new Sharp\Jobs\Jobs($database, new IdleClock(new Sharp\Time\Instant(1_000_000)), new Sharp\Testing\FakeConsole(), new Sharp\Testing\FakeRandom(1));
$rows = fn () => json_encode(drive($database->query('SELECT state, attempts FROM sharp_jobs ORDER BY id')));
$work = function () use ($jobs, $rows) {
    echo drive($jobs->work(new Sharp\Jobs\WorkOptions()))->code, ' ', json_encode(App\Billing\Courier::$booked), ' ', $rows(), "\n";
};

drive($jobs->enqueue(new App\Billing\Stop(1)));
drive($jobs->enqueue(new App\Billing\Stop(2)));
drive($database->execute("UPDATE sharp_jobs SET state = 'running', taken_at = 998201, run_at = 0 WHERE id = 1"));
$work();
drive($database->execute("UPDATE sharp_jobs SET taken_at = 998200"));
$work();
drive($jobs->enqueue(new App\Billing\Once()));
$work();
remove_project($root);
?>
--EXPECT--
0 [2] [{"state":"running","attempts":0}]
0 [2,1] []
0 [2,1] [{"state":"failed","attempts":1}]
