--TEST--
floor and ceiling give a held key itself and null past the ends, and a range holds its start and leaves its end out
--FILE--
<?php
require __DIR__ . '/Container.inc';

use Sharp\Collections\PriorityQueue;
use Sharp\Collections\SortedMap;
use Sharp\Collections\SortedSet;

$root = container_project('and-71');
$map = new SortedMap();
$set = new SortedSet();
foreach ([10, 20, 30] as $key) {
    $map->set($key, $key);
    $set->add($key);
}
foreach ([$map, $set] as $sorted) {
    echo json_encode([$sorted->floor(20), $sorted->ceiling(20), $sorted->floor(9), $sorted->ceiling(31)]), "\n";
}
echo json_encode([$map->range(10, 30)->keys(), $set->range(10, 30)->toList()]), "\n";
echo json_encode([$map->range(30, 10)->keys(), $set->range(30, 10)->toList()]), "\n";
remove_project($root);
?>
--EXPECT--
[20,20,null,null]
[20,20,null,null]
[[10,20],[10,20]]
[[],[]]
