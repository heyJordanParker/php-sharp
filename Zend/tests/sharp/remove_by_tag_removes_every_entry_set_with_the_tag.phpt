--TEST--
Cache.removeByTag removes every entry set with the tag and no other, on SystemCache and on FakeCache, an entry set again with other tags leaves its old tag, and a tag with no entries is no error
--EXTENSIONS--
pdo_sqlite
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

$path = sys_get_temp_dir() . '/sharp-cache-tags-' . getmypid() . '.sqlite';
$caches = ['SystemCache' => new Sharp\Data\SystemCache($path), 'FakeCache' => new Sharp\Testing\FakeCache()];
foreach ($caches as $name => $cache) {
    Sharp\Internal\drive($cache->set('a', 'one', null, ['orders']));
    Sharp\Internal\drive($cache->set('b', 'two', null, ['orders', 'recent']));
    Sharp\Internal\drive($cache->set('c', 'three'));
    Sharp\Internal\drive($cache->set('d', 'four', null, ['orders']));
    Sharp\Internal\drive($cache->set('d', 'five', null, ['recent']));
    Sharp\Internal\drive($cache->removeByTag('orders'));
    Sharp\Internal\drive($cache->removeByTag('nothing-has-this'));
    echo $name, ': ', json_encode(array_map(fn (string $key) => Sharp\Internal\drive($cache->get($key)), ['a', 'b', 'c', 'd'])), "\n";
    $made = 0;
    Sharp\Internal\drive($cache->getOrCreate('e', function () use (&$made): Generator { $made++; return 'six'; yield; }, null, ['recent']));
    Sharp\Internal\drive($cache->removeByTag('recent'));
    echo $name, ' after recent: ', json_encode(array_map(fn (string $key) => Sharp\Internal\drive($cache->get($key)), ['b', 'c', 'd', 'e'])), "\n";
}
unset($caches, $cache);
unlink($path);
?>
--EXPECT--
SystemCache: [null,null,"three","five"]
SystemCache after recent: [null,"three",null,null]
FakeCache: [null,null,"three","five"]
FakeCache after recent: [null,"three",null,null]
