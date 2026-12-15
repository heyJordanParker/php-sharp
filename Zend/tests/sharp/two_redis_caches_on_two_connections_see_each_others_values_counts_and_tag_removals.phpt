--TEST--
Two RedisCache instances on two connections to one Redis see each other's set, increment and removeByTag, as two machines that share the server do
--SKIPIF--
<?php if (!is_string(getenv('SHARP_TEST_REDIS'))) die('skip SHARP_TEST_REDIS names no Redis server'); ?>
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

use Sharp\Data\RedisCache;
use Sharp\Data\RedisConnection;
use Sharp\Time\Duration;

$url = getenv('SHARP_TEST_REDIS');
$first = new RedisCache(new RedisConnection($url));
$second = new RedisCache(new RedisConnection($url));
$run = fn (Generator $call) => Sharp\Internal\drive($call);

$run($first->remove('greeting'));
$run($first->remove('visits'));
$run($first->remove('order:1'));
$run($first->remove('order:2'));

$run($first->set('greeting', 'hello'));
echo 'second reads: ', $run($second->get('greeting')) ?? 'null', "\n";

echo 'first counts: ', $run($first->increment('visits', 2, Duration::ofMinutes(1))), "\n";
echo 'second counts: ', $run($second->increment('visits')), "\n";

$run($first->set('order:1', 'one', null, ['orders']));
$run($first->set('order:2', 'two', null, ['orders', 'recent']));
$run($second->removeByTag('orders'));
echo 'after the tag: ', $run($first->get('order:1')) ?? 'null', ' ', $run($first->get('order:2')) ?? 'null', "\n";

$run($first->set('greeting', 'text'));
try {
    $run($second->increment('greeting'));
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
