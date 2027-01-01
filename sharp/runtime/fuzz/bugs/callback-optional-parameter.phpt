--TEST--
A PHP function as a callback gets the key too
--FILE--
<?php
var_dump(array_find([8 => "9"], 'intval'));
?>
--EXPECT--
NULL
