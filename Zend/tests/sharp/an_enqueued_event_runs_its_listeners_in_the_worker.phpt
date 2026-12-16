--TEST--
An event that Jobs.enqueue stores runs its listeners once when Jobs.work takes its row, each listener on a new object and every listener on the services of one scope of the job's own, and the row is deleted once they return
--EXTENSIONS--
pdo_sqlite
pcntl
--FILE--
<?php
require __DIR__ . '/Container.inc';
require __DIR__ . '/install_tables.inc';

$root = container_project('jobs-worker', [
    'app/Billing/Module.sharp' => <<<'SHARP'
        namespace App.Billing;

        module
        {
            scoped Receipt = Receipt;
        }
        SHARP,
    'app/Billing/Receipt.sharp' => <<<'SHARP'
        namespace App.Billing;

        public class Receipt
        {
            private int issued = 0;

            public int next()
            {
                this.issued += 1;

                return this.issued;
            }
        }
        SHARP,
    'app/Billing/InvoiceDue.sharp' => <<<'SHARP'
        namespace App.Billing;

        public event InvoiceDue(int orderId, string note);
        SHARP,
    'app/Billing/Log.sharp' => <<<'SHARP'
        namespace App.Billing;

        public class Log
        {
            public static List<string> lines { get; set; } = [];
        }
        SHARP,
    'app/Billing/Ledger.sharp' => <<<'SHARP'
        namespace App.Billing;

        public class Ledger
        {
            public Ledger(private Receipt receipt) { }

            public void record(InvoiceDue e) on InvoiceDue
            {
                Log.lines.add(`ledger ${e.orderId} receipt ${this.receipt.next()}`);
            }
        }
        SHARP,
    'app/Billing/Mailer.sharp' => <<<'SHARP'
        namespace App.Billing;

        public class Mailer
        {
            public Mailer(private Receipt receipt) { }

            public void send(InvoiceDue e) on InvoiceDue
            {
                Log.lines.add(`mailer ${e.orderId} ${e.note} receipt ${this.receipt.next()}`);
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

$database = new Sharp\Data\SystemSqliteDatabase(':memory:');
install_tables($database, jobs: true, locks: false);
$jobs = new Sharp\Jobs\Jobs($database, new IdleClock(new Sharp\Time\Instant(1_000_000)), new Sharp\Testing\FakeConsole(), new Sharp\Testing\FakeRandom(1));

Sharp\Internal\drive($jobs->enqueue(new App\Billing\InvoiceDue(7, 'overdue')));
Sharp\Internal\drive($jobs->enqueue(new App\Billing\InvoiceDue(8, 'paid')));
echo 'stored: ', Sharp\Internal\drive($database->scalar('SELECT COUNT(*) FROM sharp_jobs')), "\n";
echo 'listeners before the worker: ', count(App\Billing\Log::$lines), "\n";

try {
    Sharp\Internal\drive($jobs->work(new Sharp\Jobs\WorkOptions()));
} catch (RuntimeException $e) {
    echo $e->getMessage(), "\n";
}
echo implode("\n", App\Billing\Log::$lines), "\n";
echo 'stored after: ', Sharp\Internal\drive($database->scalar('SELECT COUNT(*) FROM sharp_jobs')), "\n";
remove_project($root);
?>
--EXPECT--
stored: 2
listeners before the worker: 0
the worker found no job due
ledger 7 receipt 1
mailer 7 overdue receipt 2
ledger 8 receipt 1
mailer 8 paid receipt 2
stored after: 0
