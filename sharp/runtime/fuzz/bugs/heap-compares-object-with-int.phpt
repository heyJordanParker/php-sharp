--TEST--
A heap compares an object with an int
--FILE--
<?php
set_error_handler(fn () => true);
$heap = new SplMinHeap;
$heap->insert(new stdClass);
$heap->insert(5);
echo count($heap), "\n";
?>
--EXPECT--
2
