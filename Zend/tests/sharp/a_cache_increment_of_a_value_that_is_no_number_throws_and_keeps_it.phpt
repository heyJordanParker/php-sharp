--TEST--
Cache.increment of a value that is no number throws FormatException and keeps the value, on SystemCache and on FakeCache
--FILE--
<?php
require __DIR__ . '/Container.inc';

use function Sharp\Internal\drive;

$root = container_project('cache-no-number');
foreach ([new Sharp\Data\SystemCache(':memory:'), new Sharp\Testing\FakeCache()] as $cache) {
    drive($cache->set('name', 'ada'));
    try {
        drive($cache->increment('name'));
    } catch (Sharp\FormatException $refused) {
        echo $refused->getMessage(), "\n";
    }
    echo drive($cache->get('name')), "\n";
}
remove_project($root);
?>
--EXPECT--
Cache.increment: the value of "name" is no number
ada
FakeCache.increment: the value of "name" is no number
ada
