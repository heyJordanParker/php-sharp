--TEST--
A job whose event class writes UniqueFor stores nothing while a queued or running row of the same event and payload is younger than its seconds, and stores again once the row is older
--EXTENSIONS--
pdo_sqlite
pcntl
--CONFLICTS--
database
--SKIPIF--
<?php
if (getenv('SKIP_ASAN')) die('skip LeakSanitizer writes to each forked child\'s output, so the ASAN leak check of forked children covers this fork');
?>
--FILE--
<?php
require __DIR__ . '/test_database.inc';
require __DIR__ . '/Container.inc';
require __DIR__ . '/install_tables.inc';

$root = container_project('jobs-unique', [
    'app/Billing/InvoiceDue.sharp' => <<<'SHARP'
        namespace App.Billing;

        import Sharp.Jobs.UniqueFor;

        [UniqueFor(seconds: 60)]
        public event InvoiceDue(int orderId);
        SHARP,
    'app/Billing/Reminder.sharp' => <<<'SHARP'
        namespace App.Billing;

        public event Reminder(int orderId);
        SHARP,
]);

$database = new Sharp\Data\SystemSqliteDatabase(':memory:');
install_tables($database, jobs: true, locks: false);
$clock = new Sharp\Testing\FakeClock(new Sharp\Time\Instant(1_000_000));
$jobs = new Sharp\Jobs\Jobs($database, $clock, new Sharp\Testing\FakeConsole(), new Sharp\Testing\FakeRandom(1));

$rows = fn (string $event) => Sharp\Internal\drive($database->query('SELECT COUNT(*) AS n FROM sharp_jobs WHERE event = ?', [$event]))[0]['n'];

Sharp\Internal\drive($jobs->enqueue(new App\Billing\InvoiceDue(7)));
Sharp\Internal\drive($jobs->enqueue(new App\Billing\InvoiceDue(7)));
echo 'the same payload twice: ', $rows('App.Billing.InvoiceDue'), " row\n";
Sharp\Internal\drive($jobs->enqueue(new App\Billing\InvoiceDue(8)));
echo 'a different payload: ', $rows('App.Billing.InvoiceDue'), " rows\n";
Sharp\Internal\drive($jobs->enqueue(new App\Billing\Reminder(7)));
Sharp\Internal\drive($jobs->enqueue(new App\Billing\Reminder(7)));
echo 'an event with no UniqueFor, twice: ', $rows('App.Billing.Reminder'), " rows\n";
$clock->advance(new Sharp\Time\Duration(61 * 1_000_000_000));
Sharp\Internal\drive($jobs->enqueue(new App\Billing\InvoiceDue(7)));
echo 'the same payload after 61 s: ', $rows('App.Billing.InvoiceDue'), " rows\n";

// Eight connections enqueue the same 60 payloads at the same moment, on SQLite, and on PostgreSQL and MySQL when the environment
// names them as "connection|user|password": one row is stored for each payload.
$path = sys_get_temp_dir() . '/sharp-jobs-unique-' . getmypid() . '.sqlite';
$connections = ['sqlite' => fn () => new Sharp\Data\SystemSqliteDatabase($path)];
if (is_string($named = getenv('SHARP_TEST_POSTGRES'))) {
    [$connection, $user, $password] = test_database($named, 'postgres');
    $connections['postgres'] = fn () => new Sharp\Data\SystemPostgresDatabase($connection, $user, $password);
}
if (is_string($named = getenv('SHARP_TEST_MYSQL'))) {
    [$connection, $user, $password] = test_database($named, 'mysql');
    $connections['mysql'] = fn () => new Sharp\Data\SystemMySqlDatabase($connection, $user, $password);
}
$agree = [];
foreach ($connections as $provider => $connect) {
    Sharp\Internal\drive($connect()->execute('DROP TABLE IF EXISTS sharp_jobs'));
    Sharp\Internal\drive($connect()->execute('DROP TABLE IF EXISTS sharp_scheduled'));
    install_tables($connect(), jobs: true, locks: false);
    (new Sharp\Jobs\Jobs($connect(), new Sharp\Testing\FakeClock(new Sharp\Time\Instant(1_000_000)), new Sharp\Testing\FakeConsole(), new Sharp\Testing\FakeRandom(1)))
        ->enqueue(new App\Billing\Reminder(1));
    $start = microtime(true) + 1.5;
    $children = [];
    for ($child = 0; $child < 8; $child++) {
        $pid = pcntl_fork();
        if ($pid === 0) {
            $database = $connect();
            $jobs = new Sharp\Jobs\Jobs($database, new Sharp\Testing\FakeClock(new Sharp\Time\Instant(1_000_000)), new Sharp\Testing\FakeConsole(), new Sharp\Testing\FakeRandom(1));
            while (microtime(true) < $start) {
            }
            try {
                for ($order = 100; $order < 160; $order++) {
                    Sharp\Internal\drive($jobs->enqueue(new App\Billing\InvoiceDue($order)));
                }
            } catch (Throwable $e) {
                fwrite(STDERR, $e->getMessage());
                exit(1);
            }
            exit(0);
        }
        $children[] = $pid;
    }
    foreach ($children as $pid) {
        pcntl_waitpid($pid, $status);
    }
    $agree[] = Sharp\Internal\drive($connect()->scalar("SELECT COUNT(*) FROM sharp_jobs WHERE event = 'App.Billing.InvoiceDue'"));
}
echo 'eight connections at once, the rows each database stores: ', implode(',', array_unique($agree)), "\n";
@unlink($path);
remove_project($root);
?>
--EXPECT--
the same payload twice: 1 row
a different payload: 2 rows
an event with no UniqueFor, twice: 2 rows
the same payload after 61 s: 3 rows
eight connections at once, the rows each database stores: 60
