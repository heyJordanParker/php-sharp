--TEST--
Cache.increment adds to a stored number in one step, so two processes on one SystemCache file that each increment a key 1,000 times count 2,000 and see 2,000 distinct values, a missing or expired key starts from 0 and takes the expiry, a later increment keeps it, and a value that is no number throws, on SystemCache and on FakeCache
--EXTENSIONS--
pdo_sqlite
pcntl
--SKIPIF--
<?php
if (getenv('SKIP_ASAN')) die('skip LeakSanitizer writes to each forked child\'s output, so the ASAN leak check of forked children covers this fork');
?>
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

use Sharp\Time\Duration;

$path = sys_get_temp_dir() . '/sharp-cache-increment-' . getmypid() . '.sqlite';
$cache = new Sharp\Data\SystemCache($path);
Sharp\Internal\drive($cache->increment('warm'));

// Two processes, 1,000 increments of one key each, and every value each call returned.
$children = [];
foreach ([1, 2] as $child) {
    $seen = $path . ".seen$child";
    $pid = pcntl_fork();
    if ($pid === 0) {
        $mine = new Sharp\Data\SystemCache($path);
        $values = [];
        for ($i = 0; $i < 1000; $i++) {
            $values[] = Sharp\Internal\drive($mine->increment('count'));
        }
        file_put_contents($seen, implode(',', $values));
        exit(0);
    }
    $children[$pid] = $seen;
}
$returned = [];
foreach ($children as $pid => $seen) {
    pcntl_waitpid($pid, $status);
    $returned = array_merge($returned, explode(',', file_get_contents($seen)));
    unlink($seen);
}
sort($returned, SORT_NUMERIC);
echo 'count: ', Sharp\Internal\drive($cache->get('count')), ', distinct values: ', count(array_unique($returned)), ', first ', $returned[0], ', last ', $returned[1999], "\n";

// A missing key starts from 0 and takes the expiry, a later increment adds and keeps it, and the next one after the expiry starts again.
$store = new PDO("sqlite:$path");
$expiry = fn (string $key) => $store->query("SELECT expires FROM cache WHERE key = '$key'")->fetchColumn();
echo 'first: ', Sharp\Internal\drive($cache->increment('window', 1, Duration::ofSeconds(60)));
$first = $expiry('window');
echo ', second: ', Sharp\Internal\drive($cache->increment('window', 1, Duration::ofSeconds(3600)));
echo ', by 5: ', Sharp\Internal\drive($cache->increment('window', 5)), ', expiry kept: ', $expiry('window') === $first ? 'yes' : 'no', "\n";
$store->exec("UPDATE cache SET expires = " . (time() - 1) . " WHERE key = 'window'");
echo 'after the expiry: ', Sharp\Internal\drive($cache->increment('window', 1, Duration::ofSeconds(60))), ', new expiry set: ', $expiry('window') > time() ? 'yes' : 'no', "\n";
echo 'no expiry: ', Sharp\Internal\drive($cache->increment('plain')), ', expires: ', var_export($expiry('plain'), true), ', get: ', Sharp\Internal\drive($cache->get('plain')), "\n";
echo 'down: ', Sharp\Internal\drive($cache->increment('plain', -3)), "\n";

// A key whose value is no number throws, and its value stays.
foreach (['SystemCache' => $cache, 'FakeCache' => new Sharp\Testing\FakeCache()] as $name => $each) {
    Sharp\Internal\drive($each->set('text', 'abc'));
    try {
        Sharp\Internal\drive($each->increment('text'));
    } catch (UnexpectedValueException $e) {
        echo "$name: ", $e->getMessage(), ', kept: ', Sharp\Internal\drive($each->get('text')), "\n";
    }
}

$fake = new Sharp\Testing\FakeCache();
echo 'FakeCache: ', Sharp\Internal\drive($fake->increment('hits')), ',', Sharp\Internal\drive($fake->increment('hits', 2, Duration::ofSeconds(60))), ',', Sharp\Internal\drive($fake->increment('hits')), ', get: ', Sharp\Internal\drive($fake->get('hits')), "\n";
try {
    Sharp\Internal\drive($cache->increment(''));
} catch (ValueError $e) {
    echo get_class($e), ': ', $e->getMessage(), "\n";
}
unset($cache, $store);
@unlink($path);
?>
--EXPECT--
count: 2000, distinct values: 2000, first 1, last 2000
first: 1, second: 2, by 5: 7, expiry kept: yes
after the expiry: 1, new expiry set: yes
no expiry: 1, expires: NULL, get: 1
down: -2
SystemCache: Cache.increment: the value of "text" is no number, kept: abc
FakeCache: FakeCache.increment: the value of "text" is no number, kept: abc
FakeCache: 1,3,4, get: 4
Sharp\ArgumentException: Cache.increment: the key is empty
