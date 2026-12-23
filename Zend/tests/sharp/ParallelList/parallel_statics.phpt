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
require __DIR__ . '/../vendor/autoload.php';

$results = Sharp\Internal\parallelMap(range(1, 1000), static function (int $n): array {
    for ($i = 0, $x = 0; $i < 100000; $i++) {
        $x += $i;
    }

    return [$n > 900 ? ParallelList\Rates::current() * $n : $n, zend_thread_id()];
});
echo 'the last item: ', $results[999][0], ', on a thread: ', var_export($results[999][1] !== zend_thread_id(), true), "\n";
echo 'the initial value ran ', ParallelList\Rates::$runs, " time\n";

$plans = array_map(static fn (int $i): ParallelList\Plan => new ParallelList\Plan($i), range(1, 500));
$doubled = Sharp\Internal\parallelMap($plans, static function (ParallelList\Plan $plan): array {
    for ($i = 0, $x = 0; $i < 100000; $i++) {
        $x += $i;
    }

    return [$plan->doubled, zend_thread_id()];
});
echo 'computed on a thread: ', var_export($doubled[499][1] !== zend_thread_id(), true), "\n";
$computed = 0;
foreach ((array) $plans[499] as $name => $value) {
    $computed += str_ends_with($name, '#lazy') && $value === true;
}
echo 'kept by the caller: ', $computed, ', ', $plans[499]->doubled[0], ', ', $doubled[499][0][0], "\n";
?>
--EXPECT--
the last item: 3000, on a thread: true
the initial value ran 1 time
computed on a thread: true
kept by the caller: 1, 1000, 1000
