--TEST--
On parallelMap's threads a static is the caller's, and a lazy value is the caller's object's too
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
require __DIR__ . '/vendor/autoload.php';
require __DIR__ . '/ParallelList/onThreads.inc';

$results = onThreads(1000, static fn (int $count): array =>
    Sharp\Internal\parallelMap(range(1, $count), static function (int $n): array {
        for ($i = 0, $x = 0; $i < 100000; $i++) {
            $x += $i;
        }

        return [$n > 900 ? ParallelList\Rates::current() * $n : $n, zend_thread_id()];
    }));
echo 'the last item: ', end($results)[0] / count($results), ' times the count, on a thread: ', var_export(end($results)[1] !== zend_thread_id(), true), "\n";
echo 'the initial value ran ', ParallelList\Rates::$runs, " time\n";

$plans = [];
$doubled = onThreads(500, static function (int $count) use (&$plans): array {
    $plans = array_map(static fn (int $i): ParallelList\Plan => new ParallelList\Plan($i), range(1, $count));

    return Sharp\Internal\parallelMap($plans, static function (ParallelList\Plan $plan): array {
        for ($i = 0, $x = 0; $i < 100000; $i++) {
            $x += $i;
        }

        return [$plan->doubled, zend_thread_id()];
    });
});
echo 'computed on a thread: ', var_export(end($doubled)[1] !== zend_thread_id(), true), "\n";
$last = end($plans);
$computed = 0;
foreach ((array) $last as $name => $value) {
    $computed += str_ends_with($name, '#lazy') && $value === true;
}
echo 'kept by the caller: ', $computed, ', ', $last->doubled[0] / count($plans), ', ', end($doubled)[0][0] / count($plans), "\n";
?>
--EXPECT--
the last item: 3 times the count, on a thread: true
the initial value ran 1 time
computed on a thread: true
kept by the caller: 1, 2, 2
