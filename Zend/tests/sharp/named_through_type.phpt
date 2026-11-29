--TEST--
new TItem.fromJson(…) calls the required named constructor of the type argument the code runs with, a subclass's own one for a subclass, through a bound below the class that requires it, and new Self.fromJson(…) the one of the class the code is called on, and plain PHP calls the static method it runs as
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';
use NamedThroughType\Invoice;
use NamedThroughType\Record;
use NamedThroughType\Repository;

// Each row runs twice, so the JIT runs compile the methods before the second run.
for ($run = 0; $run < 2; $run++) {
    echo 'new TItem.fromJson for Repository<Invoice> and Repository<Record>: ', Repository::run(), "\n";
    $made = Invoice::fromJson(['id' => '9']);
    echo 'plain PHP calls the named constructor it runs as: ', $made::class, ' ', $made->id, "\n";
    echo 'a bound below the class that requires fromJson: ', Repository::below(), "\n";
    $parsed = Invoice::read(['id' => '5']);
    $copied = $parsed->copy();
    echo 'new Self.fromJson on the class the code is called on: ', $parsed::class, ' ', $parsed->id, ', ', $copied::class, ' ', $copied->id, ', ', Record::read(['id' => '6'])->id, "\n";
}
?>
--EXPECT--
new TItem.fromJson for Repository<Invoice> and Repository<Record>: invoice invoice 7, record record 8
plain PHP calls the named constructor it runs as: NamedThroughType\Invoice invoice 9
a bound below the class that requires fromJson: receipt receipt 3, receipt receipt 4
new Self.fromJson on the class the code is called on: NamedThroughType\Invoice invoice 5, NamedThroughType\Invoice invoice copy, record 6
new TItem.fromJson for Repository<Invoice> and Repository<Record>: invoice invoice 7, record record 8
plain PHP calls the named constructor it runs as: NamedThroughType\Invoice invoice 9
a bound below the class that requires fromJson: receipt receipt 3, receipt receipt 4
new Self.fromJson on the class the code is called on: NamedThroughType\Invoice invoice 5, NamedThroughType\Invoice invoice copy, record 6
