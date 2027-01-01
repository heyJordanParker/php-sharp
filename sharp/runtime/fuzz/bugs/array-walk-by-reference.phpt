--TEST--
array_walk() lets a named function change the values
--FILE--
<?php
function more(&$value) { $value++; }
$a = [1, 2];
array_walk($a, 'more');
echo implode(",", $a), "\n";
?>
--EXPECT--
2,3
