--TEST--
var_dump() shows an SplQueue
--FILE--
<?php
$q = new SplQueue;
$q[] = 5;
var_dump($q);
?>
--EXPECT--
object(SplQueue)#1 (2) {
  ["flags":"SplDoublyLinkedList":private]=>
  int(4)
  ["dllist":"SplDoublyLinkedList":private]=>
  array(1) {
    [0]=>
    int(5)
  }
}
