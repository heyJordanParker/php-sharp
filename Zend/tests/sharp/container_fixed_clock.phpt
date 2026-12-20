--TEST--
A test module binds Clock to new FakeClock(…) where the standard library's module binds SystemClock, so a class that takes a Clock reads the fake's instant from now() while a test of the test file's class runs, and the real time before and after it
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('container-fixed-clock', [
    'app/Billing/Module.sharp' => <<<'SHARP'
namespace App.Billing;

module
{
    transient Invoice = Invoice;
}
SHARP,
    'app/Billing/Invoice.sharp' => <<<'SHARP'
namespace App.Billing;

import Sharp.Time.Clock;

public class Invoice
{
    public Invoice(private Clock clock) { }

    public string issuedAt() => this.clock.now().toString();
}
SHARP,
    'tests/Billing/InvoiceTest.sharp' => <<<'SHARP'
namespace App.Billing;

import Sharp.Testing.FakeClock;
import Sharp.Time.Clock;
import Sharp.Time.Instant;
import Sharp.Testing.Expect;
import Sharp.Testing.Test;

module : App.Billing
{
    singleton Clock = new FakeClock(Instant.parse("2026-10-22T18:30:00Z").unwrap());
}

public class InvoiceTest
{
    [Test]
    public void checks() { Expect.that(this.one() == 1); }

    private int one() => 1;
}
SHARP,
]);
require "$root/tests/Billing/InvoiceTest.sharp";
$container = new Sharp\Container();

// The real time is between the second before the read and the second after, however long the read takes. Both come
// from DateTimeImmutable, as the real clock's now() does.
$isNow = static function () use ($container): string {
    $before = (new DateTimeImmutable())->getTimestamp();
    $issued = Sharp\Time\Instant::parse($container->get('App\Billing\Invoice')->issuedAt())->unwrap()->epochSeconds;

    return var_export($before <= $issued && $issued <= (new DateTimeImmutable())->getTimestamp(), true);
};
echo "before a test, the real time: ", $isNow(), "\n";
Sharp\Internal\startTest('App\Billing\InvoiceTest');
echo "a test of the test file's class: ", $container->get('App\Billing\Invoice')->issuedAt(), "\n";
echo "a second read in the test: ", $container->get('App\Billing\Invoice')->issuedAt(), "\n";
Sharp\Internal\endTest();
echo "after the test, the real time: ", $isNow(), "\n";
?>
--EXPECT--
before a test, the real time: true
a test of the test file's class: 2026-10-22T18:30:00Z
a second read in the test: 2026-10-22T18:30:00Z
after the test, the real time: true
