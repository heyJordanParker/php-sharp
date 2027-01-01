--TEST--
An array as the offset of an ArrayObject is a TypeError
--FILE--
<?php
$o = new ArrayObject([1]);
try {
    $o[[]] = 1;
} catch (TypeError $e) {
    echo $e->getMessage(), "\n";
}
?>
--EXPECT--
Cannot access offset of type array on ArrayObject
