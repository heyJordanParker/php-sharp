--TEST--
The first and the last of an empty sorted map or set throw
--FILE--
<?php
require __DIR__ . '/Container.inc';

use Sharp\Collections\PriorityQueue;
use Sharp\Collections\SortedMap;
use Sharp\Collections\SortedSet;

$root = container_project('first-54');
foreach ([new SortedMap(), new SortedSet()] as $empty) {
    foreach (['first', 'last'] as $end) {
        try {
            $empty->$end();
        } catch (Sharp\InvalidOperationException $refused) {
            echo $end, ': ', $refused->getMessage(), "\n";
        }
    }
}
remove_project($root);
?>
--EXPECT--
first: The map is empty.
last: The map is empty.
first: The set is empty.
last: The set is empty.
