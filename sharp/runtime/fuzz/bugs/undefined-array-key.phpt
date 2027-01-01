--TEST--
A read of a key an array has not warns
--FILE--
<?php
set_error_handler(function ($level, $message) { echo "[$message]\n"; return true; });
$a = [1];
$b = $a[5];
$c = $a["k"];
?>
--EXPECT--
[Undefined array key 5]
[Undefined array key "k"]
