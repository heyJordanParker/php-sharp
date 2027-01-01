--TEST--
min() and max() keep the first of two equal values
--FILE--
<?php
var_dump(min(12, true), min(true, 12), max("10", 10), min("10", 10));
?>
--EXPECT--
bool(true)
int(12)
string(2) "10"
int(10)
