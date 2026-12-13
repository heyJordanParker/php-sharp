--TEST--
Eight MySQL connections that each enqueue the same unique job inside a transaction, hold it 200 ms and commit store one row, since the lock Jobs.enqueue takes is released when the outermost transaction ends
--EXTENSIONS--
pdo_sqlite
pcntl
--SKIPIF--
<?php if (!is_string(getenv('SHARP_TEST_MYSQL'))) die('skip SHARP_TEST_MYSQL names no MySQL server'); ?>
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('jobs-unique-transaction', [
    'app/Billing/InvoiceDue.sharp' => <<<'SHARP'
        namespace App.Billing;

        import Sharp.Jobs.UniqueFor;

        [UniqueFor(seconds: 60)]
        public event InvoiceDue(int orderId);
        SHARP,
]);

[$connection, $user, $password] = explode('|', getenv('SHARP_TEST_MYSQL'));
$connect = fn () => new Sharp\Data\SystemMySqlDatabase($connection, $user, $password);
$clock = fn () => new Sharp\Testing\FakeClock(new Sharp\Time\Instant(1_000_000));
$connect()->execute('DROP TABLE IF EXISTS sharp_jobs');
(new Sharp\Jobs\Jobs($connect(), $clock(), new Sharp\Testing\FakeConsole(), new Sharp\Testing\FakeRandom(1)))
    ->enqueue(new App\Billing\InvoiceDue(1));

$start = microtime(true) + 1.5;
$children = [];
for ($child = 0; $child < 8; $child++) {
    $pid = pcntl_fork();
    if ($pid === 0) {
        $own = $connect();
        $jobs = new Sharp\Jobs\Jobs($own, $clock(), new Sharp\Testing\FakeConsole(), new Sharp\Testing\FakeRandom(1));
        while (microtime(true) < $start) {
        }
        try {
            $own->transaction(function () use ($jobs) {
                $jobs->enqueue(new App\Billing\InvoiceDue(5));
                usleep(200_000);
            });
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
echo 'rows stored: ', $connect()->scalar("SELECT COUNT(*) FROM sharp_jobs WHERE event = 'App.Billing.InvoiceDue'"), "\n";
remove_project($root);
?>
--EXPECT--
rows stored: 1
