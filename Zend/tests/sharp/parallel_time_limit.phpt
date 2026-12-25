--TEST--
The caller's time limit stops the threads of parallelMap
--EXTENSIONS--
opcache
--SKIPIF--
<?php
if (!PHP_ZTS) die('skip the threads need a thread-safe engine');
if ((int) shell_exec('getconf _NPROCESSORS_ONLN') < 2) die('skip one core');
?>
--INI--
opcache.enable_cli=1
opcache.file_update_protection=0
--FILE--
<?php
set_time_limit(1);
Sharp\Internal\parallelMap(range(1, 1000), static function (int $n): int {
    while (true) {
        $n++;
    }
});
?>
--EXPECTF--
Fatal error: Maximum execution time of 1 second exceeded in %s on line %d
