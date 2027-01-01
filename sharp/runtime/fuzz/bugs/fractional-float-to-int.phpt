--TEST--
A float with a fraction is cut for an int parameter, and deprecated
--FILE--
<?php
set_error_handler(function ($level, $message) { echo "[$message]\n"; return true; });
echo str_repeat("a", 2.5), "\n";
?>
--EXPECT--
[Implicit conversion from float 2.5 to int loses precision]
aa
