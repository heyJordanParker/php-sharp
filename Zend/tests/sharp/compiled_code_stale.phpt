--TEST--
The engine never runs the code of a compiled file whose source changed since mago compiled it, and runs the new code once it compiles again
--EXTENSIONS--
zend_test
--FILE--
<?php
require __DIR__ . '/project.inc';

// Runs Demo\Shop::run(1) from the project at $root in a process of its own, without opcache.
function run_shop(string $root): void
{
    $code = 'try { require ' . var_export("$root/Shop.sharp", true) . '; require ' . var_export("$root/Counter.sharp", true)
        . '; echo Demo\Shop::run(1), "\n"; } catch (CompileError $e) { echo get_class($e), ": ", $e->getMessage(), "\n"; }';
    echo shell_exec(escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' -n -r ' . escapeshellarg($code));
}

$root = compile_project('stale-code', ['Shop.sharp' => SHOP, 'Counter.sharp' => COUNTER]);
run_shop($root);

file_put_contents("$root/Shop.sharp", str_replace('return counter.add(amount);', 'return counter.add(amount) + 10;', SHOP));
run_shop($root);

run_mago($root);
run_shop($root);
remove_project($root);
?>
--EXPECT--
1
CompileError: Shop.sharp is out of date (Shop.sharp changed). Run vendor/bin/mago compile.
11
