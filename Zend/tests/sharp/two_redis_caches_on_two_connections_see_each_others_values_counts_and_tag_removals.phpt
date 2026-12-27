--TEST--
Two RedisCache instances on two connections to one Redis see each other's set, increment and removeByTag, as two machines that share the server do
--SKIPIF--
<?php if (!is_string(getenv('SHARP_TEST_REDIS'))) die('skip SHARP_TEST_REDIS names no Redis server'); ?>
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

use Sharp\Data\RedisCache;
use Sharp\Data\SystemRedisConnection;
use Sharp\Time\Duration;

$url = getenv('SHARP_TEST_REDIS');
$first = new RedisCache(new SystemRedisConnection($url));
$second = new RedisCache(new SystemRedisConnection($url));

$first->remove('greeting');
$first->remove('visits');
$first->remove('order:1');
$first->remove('order:2');

$first->set('greeting', 'hello');
echo 'second reads: ', $second->get('greeting') ?? 'null', "\n";

echo 'first counts: ', $first->increment('visits', 2, Duration::ofMinutes(1)), "\n";
echo 'second counts: ', $second->increment('visits'), "\n";

$first->set('order:1', 'one', null, ['orders']);
$first->set('order:2', 'two', null, ['orders', 'recent']);
$second->removeByTag('orders');
echo 'after the tag: ', $first->get('order:1') ?? 'null', ' ', $first->get('order:2') ?? 'null', "\n";

$first->set('greeting', 'text');
try {
    $second->increment('greeting');
} catch (UnexpectedValueException $e) {
    echo $e->getMessage(), "\n";
}
?>
--EXPECT--
second reads: hello
first counts: 2
second counts: 3
after the tag: null null
Cache.increment: the value of "greeting" is no number
