--TEST--
MultipleIterator walks two iterators
--FILE--
<?php
$both = new MultipleIterator;
$both->attachIterator(new ArrayIterator([1]));
$both->attachIterator(new ArrayIterator([2]));
foreach ($both as $values) {
    echo json_encode($values), "\n";
}
?>
--EXPECT--
[1,2]
