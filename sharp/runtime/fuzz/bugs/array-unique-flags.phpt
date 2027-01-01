--TEST--
array_unique() compares as its flag says
--FILE--
<?php
echo json_encode(array_unique(["1", "01", 1], SORT_REGULAR)), json_encode(array_unique(["a", "A"], SORT_STRING | SORT_FLAG_CASE)), "\n";
?>
--EXPECT--
["1"]["a"]
