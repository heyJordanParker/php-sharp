--TEST--
A property a class does not declare is created, and deprecated
--FILE--
<?php
set_error_handler(function ($level, $message) { echo "[$message]\n"; return true; });
class A {}
$a = new A;
$a->b = 1;
echo $a->b, "\n";
?>
--EXPECT--
[Creation of dynamic property A::$b is deprecated]
1
