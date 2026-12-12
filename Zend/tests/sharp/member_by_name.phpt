--TEST--
Class<T>.method(), property() and field() give the element of the member list that bears the name, the same object the list holds, and null for a name no member has and for a type that is no class
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php'; require_once __DIR__ . '/harness/Reach.inc';

[$method, $listed] = \App\Names\Reach::stat(\App\Names\Report::class, 'method');
var_dump($method === $listed);
echo implode(' ', App\Names\Report::named()), "\n";
var_dump(\App\Names\Reach::stat(\App\Names\Report::class, 'absent'));
var_dump(\App\Names\Reach::stat(\App\Names\Report::class, 'noClass'));
?>
--EXPECT--
bool(true)
balance balance
array(3) {
  [0]=>
  NULL
  [1]=>
  NULL
  [2]=>
  NULL
}
array(3) {
  [0]=>
  NULL
  [1]=>
  NULL
  [2]=>
  NULL
}
