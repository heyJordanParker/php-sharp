--TEST--
Two RedisRateLimits on two connections share one key's permits within its window, the window resets once it ends, reset gives the key a full window again, and a take of no permit spends none
--SKIPIF--
<?php if (!is_string(getenv('SHARP_TEST_REDIS'))) die('skip SHARP_TEST_REDIS names no Redis server'); ?>
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

use Sharp\Data\RedisConnection;
use Sharp\Net\RedisRateLimits;
use Sharp\Time\Duration;

$url = getenv('SHARP_TEST_REDIS');
$redis = new RedisConnection($url);
$first = new RedisRateLimits($redis);
$second = new RedisRateLimits(new RedisConnection($url));
$minute = Duration::ofMinutes(1);
$show = fn (?Duration $wait) => $wait === null ? 'go' : ($wait->seconds > 50 && $wait->seconds <= 60 ? 'wait' : "wait of {$wait->milliseconds} ms");
$take = fn (RedisRateLimits $limits, int $permitCount = 1) => $show(Sharp\Internal\drive($limits->take('signin', 3, $minute, $permitCount)));

Sharp\Internal\drive($first->reset('signin'));
echo 'shared: ', $take($first), ' ', $take($second), ' ', $take($first), ' ', $take($second), "\n";

// The window ends when Redis expires its count, which the test makes happen now.
Sharp\Internal\drive($redis->command(['PEXPIREAT', 'sharp:rate:signin', '1']));
echo 'after the window: ', $take($second), ' ', $take($first), ' ', $take($second), ' ', $take($first), "\n";

Sharp\Internal\drive($second->reset('signin'));
echo 'after the reset: ', $take($first), ' ', $take($second), ' ', $take($first), ' ', $take($second), "\n";

Sharp\Internal\drive($first->reset('signin'));
echo 'looks: ', $take($first, 0), ' ', $take($first), ' ', $take($second, 0), ' ', $take($first), ' ', $take($second), ' ', $take($first, 0), ' ', $take($second), "\n";
?>
--EXPECT--
shared: go go go wait
after the window: go go go wait
after the reset: go go go wait
looks: go go go go go wait wait
