--TEST--
An array as text warns
--FILE--
<?php
set_error_handler(function ($level, $message) { echo "[$message]\n"; return true; });
echo "a" . [], "\n";
?>
--EXPECT--
[Array to string conversion]
aArray
