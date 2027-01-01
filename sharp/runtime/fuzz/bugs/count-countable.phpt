--TEST--
count() asks a Countable object
--FILE--
<?php
echo count(new ArrayObject([1, 2])), count(new SplFixedArray(3)), "\n";
?>
--EXPECT--
23
