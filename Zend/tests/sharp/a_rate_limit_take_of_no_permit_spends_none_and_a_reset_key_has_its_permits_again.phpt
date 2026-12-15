--TEST--
RateLimits.take with permitCount 0 gives null while the key has a permit left and the wait once it has none, spending nothing, reset gives the key a full window again, and a permitCount below 0 or above permits throws ValueError, on FakeRateLimits
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

use Sharp\Time\Duration;

$limits = new Sharp\Testing\FakeRateLimits(new Sharp\Time\Instant(1_000_000));
$minute = Duration::ofMinutes(1);
$show = fn (?Duration $wait) => $wait === null ? 'go' : $wait->seconds . 's';

$seen = [];
foreach ([0, 1, 0, 1, 0, 1] as $permitCount) {
    $seen[] = $show(Sharp\Internal\drive($limits->take('signin', 2, $minute, $permitCount)));
}
echo 'looks and takes: ', implode(' ', $seen), "\n";

$limits->advance(Duration::ofSeconds(20));
echo 'a look 20 seconds on: ', $show(Sharp\Internal\drive($limits->take('signin', 2, $minute, 0))), "\n";

Sharp\Internal\drive($limits->reset('signin'));
echo 'after the reset: ', $show(Sharp\Internal\drive($limits->take('signin', 2, $minute))), ' ', $show(Sharp\Internal\drive($limits->take('signin', 2, $minute))), ' ', $show(Sharp\Internal\drive($limits->take('signin', 2, $minute))), "\n";

foreach ([-1, 3] as $permitCount) {
    try {
        Sharp\Internal\drive($limits->take('signin', 2, $minute, $permitCount));
    } catch (ValueError $e) {
        echo $e->getMessage(), "\n";
    }
}
?>
--EXPECT--
looks and takes: go go go go 60s 60s
a look 20 seconds on: 40s
after the reset: go go 60s
RateLimits.take: permitCount is -1, and it must be from 0 to permits, 2
RateLimits.take: permitCount is 3, and it must be from 0 to permits, 2
