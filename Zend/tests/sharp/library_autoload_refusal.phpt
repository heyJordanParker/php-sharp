--TEST--
A standard library whose native bodies differ from the engine's boots when autoload.php is required, and the engine refuses its first .sharp class, so no .sharp file loads, whether PSR-4 or the class map finds .sharp classes
--FILE--
<?php
foreach (['psr4', 'classmap'] as $layout) {
    echo "== $layout\n";
    echo shell_exec(escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' -n ' . escapeshellarg(__DIR__ . '/library_autoload.inc') . " changed $layout 0.1.0 " . escapeshellarg('App\Clock') . ' 2>&1');
}
?>
--EXPECT--
== psr4
booted, with no library class declared
class map handed to Composer: []
CompileError: This project was compiled by PHP# <engine version> from other sources than this engine. Run `sharp build` again, or reinstall PHP#.
0 .sharp files included
== classmap
booted, with no library class declared
class map handed to Composer: []
CompileError: This project was compiled by PHP# <engine version> from other sources than this engine. Run `sharp build` again, or reinstall PHP#.
0 .sharp files included
