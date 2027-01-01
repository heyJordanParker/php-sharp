--TEST--
array_column() of whole rows keeps rows that are objects or arrays
--FILE--
<?php
echo json_encode(array_column([[1], [2]], null)), json_encode(array_column(["a", [2]], null)), "\n";
?>
--EXPECT--
[[1],[2]]["a",[2]]
