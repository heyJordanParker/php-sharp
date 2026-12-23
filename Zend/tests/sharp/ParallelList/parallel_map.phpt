--TEST--
Sharp\Internal\parallelMap and parallelFilter give map's and filter's lists, on more than one thread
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
function slow(): void
{
    for ($i = 0, $x = 0; $i < 20000; $i++) {
        $x += $i;
    }
}

$numbers = range(1, 2000);
$work = static function (int $n): array {
    for ($i = 0, $x = 0; $i < 100000; $i++) {
        $x += $i;
    }

    return [$n * 2, zend_thread_id()];
};
$results = Sharp\Internal\parallelMap($numbers, $work);
var_dump(array_column($results, 0) === array_map(static fn (int $n): int => $n * 2, $numbers));
var_dump(count(array_unique(array_column($results, 1))) > 1);

$limit = 1000;
$kept = Sharp\Internal\parallelFilter($numbers, static function (int $n) use ($limit): bool {
    for ($i = 0, $x = 0; $i < 20000; $i++) {
        $x += $i;
    }

    return $n > $limit;
});
var_dump($kept === range(1001, 2000));

$word = 'a string the caller holds';
$echoed = Sharp\Internal\parallelMap($numbers, static function (int $n) use ($word): string {
    for ($i = 0, $x = 0; $i < 20000; $i++) {
        $x += $i;
    }

    return $word;
});
var_dump(count($echoed), $echoed[1999] === $word);

try {
    Sharp\Internal\parallelMap($numbers, static function (int $n): int {
        for ($i = 0, $x = 0; $i < 20000; $i++) {
            $x += $i;
        }
        if ($n === 700 || $n === 1500) {
            throw new RuntimeException("item $n");
        }

        return $n;
    });
} catch (RuntimeException $e) {
    echo $e->getMessage(), "\n";
}

var_dump(Sharp\Internal\parallelMap([], $work));
var_dump(Sharp\Internal\parallelMap([3, 4], static fn (int $n): int => $n * $n));
?>
--EXPECT--
bool(true)
bool(true)
bool(true)
int(2000)
bool(true)
item 700
array(0) {
}
array(2) {
  [0]=>
  int(9)
  [1]=>
  int(16)
}
