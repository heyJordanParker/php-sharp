--TEST--
parse_ini_string() ends a quoted value at its quote
--FILE--
<?php
var_dump(parse_ini_string("k = 'v' ; c"));
?>
--EXPECT--
array(1) {
  ["k"]=>
  string(1) "v"
}
