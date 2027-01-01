--TEST--
strtotime() of a no-break space is no time
--FILE--
<?php
var_dump(strtotime("\u{a0}"));
?>
--EXPECT--
bool(false)
