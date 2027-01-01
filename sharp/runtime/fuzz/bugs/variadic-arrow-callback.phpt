--TEST--
array_map() hands a variadic arrow function its values
--FILE--
<?php
echo json_encode(array_map(fn (...$values) => $values, [1, 2], [3, 4])), "\n";
?>
--EXPECT--
[[1,3],[2,4]]
