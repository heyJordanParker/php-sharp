--TEST--
Data in and out, spec section 10: Json.encode writes a struct by its keys, a value as text by its toString() and a family's variant with its name under the tag's key, leaving out a null field marked omitNull, and Json.parse<T> and Query.parse<T> read it back through the one reader: a list of structs, a tagged data enum, a tagged abstract class and a sealed interface by their names, a union of two structs and a union of scalars in the order the field writes them, a scalar from JSON as it is and from a query's text, and a query's number from its text, each bad field one ParseError problem under its path, a long text cut at 40 bytes. typeof(Self).withTag builds a family's variant by its name, or gives null
--FILE--
<?php
function attempt(callable $call): void
{
    try {
        var_dump($call());
    } catch (Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), ' in ', basename($e->getFile()), ' on line ', $e->getLine(), "\n";
    }
}
require __DIR__ . '/vendor/autoload.php'; require_once __DIR__ . '/harness/Reach.php';

use DataInOut\Ledger;
use DataInOut\Letter;
use DataInOut\Parcel;
use DataInOut\Shipment;

echo "Payment\n";
echo Ledger::encoded('SAVE10'), "\n";
echo Ledger::encoded(null), "\n";
var_dump(Ledger::roundTrips('SAVE10'), Ledger::roundTrips(null));
var_dump(Ledger::couponOf('{"return_url":"https://shop.test/done","amount":"1.50","paidAt":"2026-10-22T18:30:00Z","method":{"type":"card","last4":"4242"}}'));
attempt(fn () => Ledger::couponOf('{"return_url":"https://shop.test/done","amount":"one","paidAt":"2026-10-22T18:30:00Z","method":{"type":"cash"}}'));

echo "List\n";
var_dump(Ledger::payments('[' . Ledger::encoded(null) . ',' . Ledger::encoded('SAVE10') . ']'));
attempt(fn () => Ledger::payments('[' . Ledger::encoded(null) . ',{"amount":"2"}]'));

echo "Families\n";
var_dump(get_class(Ledger::method('{"type":"bank","iban":"DE89"}')));
attempt(fn () => Ledger::method('{"type":"cash"}'));
attempt(fn () => Ledger::method('{"iban":"DE89"}'));
var_dump(get_class(\DataInOut\Reach::stat(\DataInOut\Ledger::class, 'methodOf', ['type' => 'card', 'last4' => '1111'])), \DataInOut\Reach::stat(\DataInOut\Ledger::class, 'methodOf', ['type' => 'cash']));
echo Ledger::paid(), "\n";
var_dump(Ledger::result(Ledger::paid()));
attempt(fn () => Ledger::result('{"status":"refunded"}'));
echo Ledger::shipment(new Letter('to Ann')), "\n";
$shipment = Ledger::shipmentOf(Ledger::shipment(new Letter('to Ann')));
var_dump(get_class($shipment), $shipment->label);
var_dump(get_class(Ledger::shipmentOf('{"kind":"parcel","label":"box 3"}')));

echo "withTag\n";
$built = Shipment::fromRow('letter', 'to Bo');
var_dump(get_class($built), $built->label);
var_dump(Shipment::knows('parcel'), Shipment::knows('crate'));
attempt(fn () => Shipment::fromRow('crate', 'none'));

echo "Query\n";
var_dump(Ledger::search('q=shoes&page=2'));
var_dump(Ledger::search('q=shoes')->page);
attempt(fn () => Ledger::search('q=shoes&page=x'));
attempt(fn () => Ledger::search('q=shoes&page=' . str_repeat('9x', 30)));

echo "Union\n";
$prize = Ledger::prize('{"first":{"code":"A"},"rest":[{"code":"B"}]}');
var_dump(get_class($prize->first), get_class($prize->rest[0]));

echo "Scalars\n";
foreach (['a', 3, 1.5, true, null] as $value) {
    var_dump(\DataInOut\Reach::stat(\DataInOut\Ledger::class, 'property', ['default' => $value])->default);
}
attempt(fn () => \DataInOut\Reach::stat(\DataInOut\Ledger::class, 'property', ['default' => [1]]));
var_dump(Ledger::propertyOf('{"default":3,"size":"3"}'));
echo Ledger::encodedProperty(Ledger::propertyOf('{"default":1.5,"size":2}')), "\n";
var_dump(Ledger::propertyFrom('default=3&size=3'), Ledger::propertyFrom('size=big')->size);

echo "Enums\n";
foreach (['"level":"H7"', '"level":7', '"level":null', '"level":"h1","column":7', '"level":"h1","sub":"H7"', '"level":"h1","more":["h2","H7"]', '"level":"h1","either":"H7"'] as $fields) {
    attempt(fn () => \DataInOut\Headlines::decoded('{' . $fields . '}'));
}
attempt(fn () => \DataInOut\Headlines::queried('level=H7'));
attempt(fn () => \DataInOut\Headlines::queried('level=h1&column=7'));
attempt(fn () => \DataInOut\Reach::stat(\DataInOut\Headlines::class, 'parsed', ['level' => 'H7']));
attempt(fn () => \DataInOut\Reach::stat(\DataInOut\Headlines::class, 'typed', ['level' => 'H7']));
attempt(fn () => \DataInOut\Accounts::statusOf('{"id":1,"balance":"1.00","status":"gone"}'));
attempt(fn () => \DataInOut\Reach::stat(\DataInOut\Headlines::class, 'count', ['h1']));
?>
--EXPECTF--
Payment
{"return_url":"https://shop.test/done","amount":"1.50","paidAt":"2026-10-22T18:30:00Z","coupon":"SAVE10","method":{"type":"card","last4":"4242"}}
{"return_url":"https://shop.test/done","amount":"1.50","paidAt":"2026-10-22T18:30:00Z","method":{"type":"card","last4":"4242"}}
bool(true)
bool(true)
NULL
Sharp\InvalidOperationException: amount: Decimal.parse: "one" is not a decimal number, such as "-12.50"; method.type: expected bank or card, got string 'cash' in Result.sharp on line %d
List
int(2)
Sharp\InvalidOperationException: [1].return_url: missing; [1].paidAt: missing; [1].method: missing in Result.sharp on line %d
Families
string(14) "DataInOut\Bank"
Sharp\InvalidOperationException: type: expected bank or card, got string 'cash' in Result.sharp on line %d
Sharp\InvalidOperationException: type: missing in Result.sharp on line %d
string(14) "DataInOut\Card"
NULL
{"status":"paid","transactionId":"tx_1"}
object(DataInOut\PaymentResult\Paid)#%d (1) {
  ["transactionId"]=>
  string(4) "tx_1"
}
Sharp\InvalidOperationException: status: expected declined or paid, got string 'refunded' in Result.sharp on line %d
{"kind":"letter","label":"to Ann"}
string(16) "DataInOut\Letter"
string(6) "to Ann"
string(16) "DataInOut\Parcel"
withTag
string(16) "DataInOut\Letter"
string(5) "to Bo"
bool(true)
bool(false)
Sharp\ArgumentException: No shipment is of the kind crate. in Shipment.sharp on line %d
Query
object(DataInOut\Search)#%d (2) {
  ["q"]=>
  string(5) "shoes"
  ["page"]=>
  int(2)
}
int(1)
Sharp\InvalidOperationException: page: expected int, got string 'x' in Result.sharp on line %d
Sharp\InvalidOperationException: page: expected int, got string '9x9x9x9x9x9x9x9x9x9x9x9x9x9x9x9x9x9x9x9x…' in Result.sharp on line %d
Union
string(17) "DataInOut\Voucher"
string(16) "DataInOut\Coupon"
Scalars
string(1) "a"
int(3)
float(1.5)
bool(true)
NULL
Sharp\InvalidOperationException: default: expected (bool|float|int|string)?, got List in Result.sharp on line %d
object(DataInOut\ComponentProperty)#%d (2) {
  ["default"]=>
  int(3)
  ["size"]=>
  string(1) "3"
}
{"default":1.5,"size":2}
object(DataInOut\ComponentProperty)#%d (2) {
  ["default"]=>
  string(1) "3"
  ["size"]=>
  int(3)
}
string(3) "big"
Enums
Sharp\InvalidOperationException: level: expected h1 or h2, got string 'H7' in Result.sharp on line %d
Sharp\InvalidOperationException: level: expected h1 or h2, got int 7 in Result.sharp on line %d
Sharp\InvalidOperationException: level: expected h1 or h2, got null in Result.sharp on line %d
Sharp\InvalidOperationException: column: expected 1, 2 or 3, got int 7 in Result.sharp on line %d
Sharp\InvalidOperationException: sub: expected h1, h2 or null, got string 'H7' in Result.sharp on line %d
Sharp\InvalidOperationException: more[1]: expected h1 or h2, got string 'H7' in Result.sharp on line %d
Sharp\InvalidOperationException: either: expected DataInOut.Column|DataInOut.HeadingLevel, got string 'H7' in Result.sharp on line %d
Sharp\InvalidOperationException: level: expected h1 or h2, got string 'H7' in Result.sharp on line %d
Sharp\InvalidOperationException: column: expected 1, 2 or 3, got int 7 in Result.sharp on line %d
Sharp\InvalidOperationException: level: expected h1 or h2, got string 'H7' in Result.sharp on line %d
Sharp\InvalidOperationException: level: expected h1 or h2, got string 'H7' in Result.sharp on line %d
Sharp\InvalidOperationException: status: expected active or frozen, got string 'gone' in Result.sharp on line %d
TypeError: DataInOut\Headlines::count(): Argument #1 ($levels) must be of type List<DataInOut.HeadingLevel>, array given: [0] expected DataInOut.HeadingLevel, got string 'h1', called in %s on line %d in Headlines.sharp on line %d
