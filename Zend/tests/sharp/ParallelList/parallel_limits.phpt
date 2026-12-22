--TEST--
The caller and the threads of parallelMap take from one memory limit, and the caller runs what they can't
--EXTENSIONS--
opcache
--SKIPIF--
<?php
if (!PHP_ZTS) die('skip the threads need a thread-safe engine');
if ((int) shell_exec('getconf _NPROCESSORS_ONLN') < 2) die('skip one core');
if (getenv('USE_ZEND_ALLOC') === '0') die('skip the limit is the allocator\'s');
?>
--INI--
opcache.enable_cli=1
opcache.file_update_protection=0
memory_limit=128M
--FILE--
<?php
$caller = zend_thread_id();
$results = Sharp\Internal\parallelMap(range(1, 100), static function (int $n): array {
    $text = str_repeat('a', 40_000_000);
    for ($i = 0, $x = 0; $i < 100000; $i++) {
        $x += $i;
    }

    return [strlen($text), zend_thread_id()];
});
var_dump(count($results), array_sum(array_column($results, 0)));
$threads = array_column($results, 1);
echo 'the caller ran the last: ', var_export($threads[99] === $caller, true), "\n";
echo 'peak under the limit: ', var_export(memory_get_peak_usage(true) <= 128 << 20, true), "\n";

Sharp\Internal\parallelMap(range(1, 100), static function (int $n): int {
    for ($i = 0, $x = 0; $i < 100000; $i++) {
        $x += $i;
    }

    return $n === 50 ? strlen(str_repeat('a', 200_000_000)) : $n;
});
?>
--EXPECTF--
int(100)
int(4000000000)
the caller ran the last: true
peak under the limit: true

Fatal error: Allowed memory size of 134217728 bytes exhausted %s in %s on line %d%A
