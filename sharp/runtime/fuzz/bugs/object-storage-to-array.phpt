--TEST--
An SplFixedArray is cast to an array
--FILE--
<?php
echo json_encode((array) SplFixedArray::fromArray([1, 2])), "\n";
?>
--EXPECT--
[1,2]
