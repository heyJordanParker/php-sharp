--TEST--
intval() reads a digit its base has not as none
--FILE--
<?php
var_dump(intval("5", 4), intval("12", 2));
?>
--EXPECT--
int(0)
int(1)
