--TEST--
`value is T` on a type parameter tests the value against the call's type argument: an int is an int and no string, a List<int> is no List<string>, and null is an int? but no int
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

var_dump(App\Probe\TypeParameterTests::run());
?>
--EXPECT--
array(7) {
  [0]=>
  bool(true)
  [1]=>
  bool(false)
  [2]=>
  bool(true)
  [3]=>
  bool(true)
  [4]=>
  bool(false)
  [5]=>
  bool(true)
  [6]=>
  bool(false)
}
