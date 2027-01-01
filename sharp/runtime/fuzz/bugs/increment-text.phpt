--TEST--
A text that is no number is incremented
--FILE--
<?php
set_error_handler(function ($level, $message) { echo "[$message]\n"; return true; });
$a = "a9";
$a++;
echo $a, "\n";
$b = "abc";
$b--;
echo $b, "\n";
?>
--EXPECT--
[Increment on non-numeric string is deprecated, use str_increment() instead]
b0
[Decrement on non-numeric string has no effect and is deprecated]
abc
