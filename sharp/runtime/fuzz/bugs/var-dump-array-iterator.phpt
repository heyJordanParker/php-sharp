--TEST--
var_dump() shows what an ArrayIterator holds
--FILE--
<?php
var_dump(new ArrayIterator([5]));
?>
--EXPECT--
object(ArrayIterator)#1 (1) {
  ["storage":"ArrayIterator":private]=>
  array(1) {
    [0]=>
    int(5)
  }
}
