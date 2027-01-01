--TEST--
true is a float to a float parameter
--FILE--
<?php
var_dump(sqrt(true), is_nan(false));
?>
--EXPECT--
float(1)
bool(false)
