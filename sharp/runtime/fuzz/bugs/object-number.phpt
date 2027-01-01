--TEST--
An object of a built-in class has a number as any other
--FILE--
<?php
$o = new ArrayObject;
echo spl_object_id($o), "\n";
?>
--EXPECT--
1
