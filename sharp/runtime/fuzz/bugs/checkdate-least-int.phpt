--TEST--
checkdate() of the least int is false
--FILE--
<?php
var_dump(checkdate(PHP_INT_MIN, 9, 2));
?>
--EXPECT--
bool(false)
