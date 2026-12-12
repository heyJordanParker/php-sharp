--TEST--
Method.typeParameters() lists a generic method's own type parameters with their bounds, makeGenericMethod makes it with type arguments it checks as makeGenericType checks a type's, and the made method's invoker and delegate run it with them, passing a thrown exception and a generator through, where one never made refuses both
--FILE--
<?php
require __DIR__ . '/type_arguments_calls.inc'; require_once __DIR__ . '/harness/Reach.inc';

var_dump(\MadeMethods\Reach::stat(\MadeMethods\Report::class, 'approved'));
$order = new App\Order(1);
echo shown(\MadeMethods\Reach::stat(\MadeMethods\Report::class, 'forwarded', $order)), "\n";
echo shown(\MadeMethods\Reach::stat(\MadeMethods\Report::class, 'delegated', $order)), "\n";
foreach (MadeMethods\Report::refusals() as $message) {
    echo $message, "\n";
}
echo MadeMethods\Report::thrown(), "\n";
$repeated = \MadeMethods\Reach::stat(\MadeMethods\Report::class, 'repeated', $order);
echo get_class($repeated), ' yields ', count(iterator_to_array($repeated, false)), "\n";
?>
--EXPECT--
array(4) {
  [0]=>
  array(1) {
    [0]=>
    string(5) "TItem"
  }
  [1]=>
  bool(true)
  [2]=>
  bool(true)
  [3]=>
  string(5) "email"
}
App\Box<App.Order>
App\Box<App.Order>
`Calls.Repository.forward` is generic, and was given no type arguments: call makeGenericMethod first.
`Calls.Repository.forward` is generic, and was given no type arguments: call makeGenericMethod first.
`Calls.Repository.forward` takes 1 type argument, and makeGenericMethod gave it 2
`Calls.Repository.forward<int>` gives `Calls.Repository.forward` type arguments outside the bounds of its type parameters
App.Order
Generator yields 2
