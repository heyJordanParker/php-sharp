--TEST--
A list of an int takes nulls
--FILE--
<?php
set_error_handler(function ($level, $message) { echo "[$message]\n"; return true; });
[$a] = 5;
var_dump($a);
?>
--EXPECT--
[Cannot use int as array]
NULL
