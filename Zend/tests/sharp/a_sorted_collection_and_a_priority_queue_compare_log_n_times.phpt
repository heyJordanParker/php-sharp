--TEST--
A read of a sorted map or set, and an enqueue or a dequeue of a priority queue, compare about log n of 1024 entries
--FILE--
<?php
require __DIR__ . '/Container.inc';

use Sharp\Collections\PriorityQueue;
use Sharp\Collections\SortedMap;
use Sharp\Collections\SortedSet;

$root = container_project('sorted-60');
$compared = 0;
$counting = function (int $a, int $b) use (&$compared) {
    $compared++;

    return $a <=> $b;
};
$map = new SortedMap($counting);
$set = new SortedSet($counting);
$queue = new PriorityQueue($counting);
for ($key = 0; $key < 1024; $key++) {
    $map->set($key, $key);
    $set->add($key);
    $queue->enqueue($key, $key);
}
$calls = [
    'map' => fn () => $map->get(700),
    'set' => fn () => $set->contains(700),
    'enqueue' => fn () => $queue->enqueue(-1, -1),
    'dequeue' => fn () => $queue->dequeue(),
];
foreach ($calls as $name => $call) {
    $compared = 0;
    $call();
    echo $name, ' ', var_export($compared > 0 && $compared <= 30, true), "\n";
}
remove_project($root);
?>
--EXPECT--
map true
set true
enqueue true
dequeue true
