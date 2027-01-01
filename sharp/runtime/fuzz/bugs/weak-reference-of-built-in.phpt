--TEST--
A WeakReference answers null once an object of a built-in class is gone
--FILE--
<?php
$o = new ArrayObject([1]);
$weak = WeakReference::create($o);
unset($o);
var_dump($weak->get() === null);
?>
--EXPECT--
bool(true)
