--TEST--
A sorted map and set treat two keys their order puts at 0 as one, which keeps the first key and the latest value
--FILE--
<?php
require __DIR__ . '/Container.inc';

use Sharp\Collections\PriorityQueue;
use Sharp\Collections\SortedMap;
use Sharp\Collections\SortedSet;

$root = container_project('sorted-62');
$anyCase = fn (string $a, string $b) => strcasecmp($a, $b);
$map = new SortedMap($anyCase);
$map->set('Ann', 1);
$map->set('ANN', 2);
echo json_encode([$map->keys(), $map->values()]), "\n";
$set = new SortedSet($anyCase);
var_dump($set->add('Ann'), $set->add('ANN'));
echo json_encode($set->toList()), "\n";
remove_project($root);
?>
--EXPECT--
[["Ann"],[2]]
bool(true)
bool(false)
["Ann"]
