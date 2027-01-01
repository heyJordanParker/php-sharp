--TEST--
A heap is cloned
--FILE--
<?php
$heap = new SplMaxHeap;
$heap->insert(1);
$other = clone $heap;
$other->insert(2);
echo count($heap), count($other), "\n";
?>
--EXPECT--
12
