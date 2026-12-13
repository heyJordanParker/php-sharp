--TEST--
A job whose event class writes UniqueFor stores nothing while a queued or running row of the same event and payload is younger than its seconds, and stores again once the row is older
--EXTENSIONS--
pdo_sqlite
pcntl
--FILE--
<?php
require __DIR__ . '/Container.inc';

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
$clock = new Sharp\Testing\FakeClock(new Sharp\Time\Instant(1_000_000));
$jobs = new Sharp\Jobs\Jobs($database, $clock, new Sharp\Testing\FakeConsole(), new Sharp\Testing\FakeRandom(1));

$rows = fn (string $event) => $database->query('SELECT COUNT(*) AS n FROM sharp_jobs WHERE event = ?', [$event])[0]['n'];

$jobs->enqueue(new App\Billing\InvoiceDue(7));
$jobs->enqueue(new App\Billing\InvoiceDue(7));
echo 'the same payload twice: ', $rows('App.Billing.InvoiceDue'), " row\n";
$jobs->enqueue(new App\Billing\InvoiceDue(8));
echo 'a different payload: ', $rows('App.Billing.InvoiceDue'), " rows\n";
$jobs->enqueue(new App\Billing\Reminder(7));
$jobs->enqueue(new App\Billing\Reminder(7));
echo 'an event with no UniqueFor, twice: ', $rows('App.Billing.Reminder'), " rows\n";
$clock->advance(new Sharp\Time\Duration(61 * 1_000_000_000));
$jobs->enqueue(new App\Billing\InvoiceDue(7));
echo 'the same payload after 61 s: ', $rows('App.Billing.InvoiceDue'), " rows\n";
remove_project($root);
?>
--EXPECT--
the same payload twice: 1 row
a different payload: 2 rows
an event with no UniqueFor, twice: 2 rows
the same payload after 61 s: 3 rows
