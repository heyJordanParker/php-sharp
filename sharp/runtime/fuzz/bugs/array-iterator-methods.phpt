--TEST--
ArrayIterator seeks and sorts
--FILE--
<?php
$it = new ArrayIterator([3, 1, 2]);
$it->asort();
$it->seek(1);
echo $it->current(), "\n";
?>
--EXPECT--
2
