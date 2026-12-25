--TEST--
Elements of one priority all leave a priority queue before a higher priority, in no set order among themselves
--FILE--
<?php
require __DIR__ . '/Container.inc';

use Sharp\Collections\PriorityQueue;
use Sharp\Collections\SortedMap;
use Sharp\Collections\SortedSet;

$root = container_project('of-76');
$queue = new PriorityQueue();
$queue->enqueue('later', 2);
foreach (['a', 'b', 'c'] as $element) {
    $queue->enqueue($element, 1);
}
$first = [$queue->dequeue(), $queue->dequeue(), $queue->dequeue()];
sort($first);
echo json_encode($first), ' ', $queue->peek(), ' ', $queue->count(), "\n";
remove_project($root);
?>
--EXPECT--
["a","b","c"] later 1
