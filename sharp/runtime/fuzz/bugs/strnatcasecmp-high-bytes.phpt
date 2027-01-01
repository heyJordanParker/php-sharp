--TEST--
strnatcasecmp() compares bytes past ASCII as bytes
--FILE--
<?php
var_dump(strnatcasecmp("\xC9", "a"), strnatcasecmp("\xE9", "\xC9"));
?>
--EXPECT--
int(1)
int(0)
