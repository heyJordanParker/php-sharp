--TEST--
sort() puts an object beside an int
--FILE--
<?php
set_error_handler(function ($level, $message) { echo "[$message]\n"; return true; });
$a = [new stdClass, 1];
sort($a);
echo count($a), "\n";
?>
--EXPECT--
[Object of class stdClass could not be converted to int]
2
