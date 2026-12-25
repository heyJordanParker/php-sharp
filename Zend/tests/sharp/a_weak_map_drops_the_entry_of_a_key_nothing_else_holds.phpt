--TEST--
A WeakMap keys by object identity and drops the entry of a key that nothing else holds
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('weak-map');
$map = new Sharp\WeakMap();
$kept = new stdClass();
$dropped = new stdClass();
$map->set($kept, 'kept');
$map->set($dropped, 'dropped');
var_dump($map->count(), $map->get(new stdClass()));
unset($dropped);
var_dump($map->count(), $map->get($kept), $map->remove($kept), $map->remove($kept), $map->containsKey($kept));
remove_project($root);
?>
--EXPECT--
int(2)
NULL
int(1)
string(4) "kept"
bool(true)
bool(false)
bool(false)
