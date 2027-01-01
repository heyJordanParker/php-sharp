--TEST--
RegexIterator filters by a pattern
--FILE--
<?php
echo json_encode(iterator_to_array(new RegexIterator(new ArrayIterator(["a1", "b"]), '/\d/'))), "\n";
?>
--EXPECT--
["a1"]
