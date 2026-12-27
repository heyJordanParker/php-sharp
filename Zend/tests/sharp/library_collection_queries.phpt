--TEST--
A tuple key of sortedBy orders its class element by the class's operator <=>
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

use Billing\Money;
use Demo\CollectionQueries;

// Money's operator <=> orders by currency first, so the 900 EUR is the smallest price.
$prices = [new Money(500, 'USD'), new Money(200, 'USD'), new Money(500, 'USD'), new Money(900, 'EUR')];
echo json_encode(CollectionQueries::byPriceThenCount([0, 1, 2, 3], $prices)), "\n";
?>
--EXPECT--
[3,1,2,0]
