--TEST--
An offset of null warns
--FILE--
<?php
set_error_handler(function ($level, $message) { echo "[$message]\n"; return true; });
$a = null;
$b = $a[1];
?>
--EXPECT--
[Trying to access array offset on null]
