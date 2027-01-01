--TEST--
LimitIterator seeks
--FILE--
<?php
$it = new LimitIterator(new ArrayIterator([1, 2, 3]), 1, 2);
$it->seek(2);
echo $it->current(), "\n";
?>
--EXPECT--
3
