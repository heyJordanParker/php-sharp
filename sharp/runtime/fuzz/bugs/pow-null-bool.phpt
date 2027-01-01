--TEST--
null and true are ints to pow()
--FILE--
<?php
var_dump(pow(4, null), pow(true, 2));
?>
--EXPECT--
int(1)
int(1)
