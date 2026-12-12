--TEST--
is, as and a match arm test every element of a collection from plain PHP and convert nothing, and test Any and a union by their members
--FILE--
<?php
require __DIR__ . '/type_arguments_entry.inc'; require_once __DIR__ . '/harness/Reach.inc';

use App\Order;
use Checks\Tally;

echo \Checks\Reach::stat(\Checks\Tally::class, 'kind', [1, 2]), ' ', \Checks\Reach::stat(\Checks\Tally::class, 'kind', [1, 'x']), ' ', \Checks\Reach::stat(\Checks\Tally::class, 'kind', ['vip' => 1.5]), ' ', \Checks\Reach::stat(\Checks\Tally::class, 'kind', ['vip' => 1]), "\n";
var_dump(\Checks\Reach::stat(\Checks\Tally::class, 'floats', [1.5]), \Checks\Reach::stat(\Checks\Tally::class, 'floats', [1]), \Checks\Reach::stat(\Checks\Tally::class, 'kept', [3]), \Checks\Reach::stat(\Checks\Tally::class, 'kept', ['a']));
// `Any` takes every value but null, and a union takes a value one of its members takes.
echo \Checks\Reach::stat(\Checks\Tally::class, 'sort', 5), ' ', \Checks\Reach::stat(\Checks\Tally::class, 'sort', 'x'), ' ', \Checks\Reach::stat(\Checks\Tally::class, 'sort', [1]), ' ', \Checks\Reach::stat(\Checks\Tally::class, 'sort', new Order(1)), ' ', \Checks\Reach::stat(\Checks\Tally::class, 'sort', 1.5), ' ', \Checks\Reach::stat(\Checks\Tally::class, 'sort', ['x']), "\n";
var_dump(\Checks\Reach::stat(\Checks\Tally::class, 'present', 0), \Checks\Reach::stat(\Checks\Tally::class, 'present', null), \Checks\Reach::stat(\Checks\Tally::class, 'scalar', 'a'), \Checks\Reach::stat(\Checks\Tally::class, 'scalar', 1.5));
var_dump(\Checks\Reach::stat(\Checks\Tally::class, 'taken', false), \Checks\Reach::stat(\Checks\Tally::class, 'taken', null), \Checks\Reach::stat(\Checks\Tally::class, 'narrowed', 7), \Checks\Reach::stat(\Checks\Tally::class, 'narrowed', [7]));
// `is Iterable<T>` reads no element of a lazy source: a PHP# Iterable carries its element type, the type its
// source was checked against or its last lambda returns, and a plain PHP Traversable is only an `Iterable` of `Any?`.
function orders(): Generator
{
    echo "read\n";
    yield new Order(1);
}
var_dump(\Checks\Reach::stat(\Checks\Tally::class, 'orders', [new Order(1)]), \Checks\Reach::stat(\Checks\Tally::class, 'orders', [1]), \Checks\Reach::stat(\Checks\Tally::class, 'ids', new Sharp\Set([1, 2])), \Checks\Reach::stat(\Checks\Tally::class, 'ids', new Sharp\Set(['a'])));
var_dump(\Checks\Reach::stat(\Checks\Tally::class, 'orders', orders()), \Checks\Reach::stat(\Checks\Tally::class, 'anything', orders()));
var_dump(\Checks\Reach::stat(\Checks\Tally::class, 'orders', Tally::held(orders())), \Checks\Reach::stat(\Checks\Tally::class, 'orders', Tally::firstOf(orders())), \Checks\Reach::stat(\Checks\Tally::class, 'ids', Tally::idsOf(orders())), \Checks\Reach::stat(\Checks\Tally::class, 'orders', Tally::idsOf(orders())));
?>
--EXPECT--
ints other prices other
bool(true)
bool(false)
array(1) {
  [0]=>
  int(3)
}
NULL
scalar scalar entry entry other other
bool(true)
bool(false)
bool(true)
bool(false)
bool(false)
string(4) "none"
int(7)
NULL
bool(true)
bool(false)
bool(true)
bool(false)
bool(false)
bool(true)
bool(true)
bool(true)
bool(true)
bool(false)
