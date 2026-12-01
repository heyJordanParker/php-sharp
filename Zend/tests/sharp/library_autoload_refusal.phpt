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
CompileError: This project's PHP# library was built for another PHP# engine than <engine version>. Require heyjordanparker/php-sharp-composer <engine version>, or install the PHP# engine the library was built for.
0 .sharp files included
== classmap
class map the plugin writes: ["App\\Clock","App\\Tick","App\\Tick\\Later","App\\Tick\\Now","App\\Timed","App\\Timed\\Defaults","App\\Ticking","App\\Ticking\\Defaults","App\\Stamp","Sharp\\Text\\StringMembers"]
booted, with no library class declared
class map handed to Composer: []
CompileError: This project's PHP# library was built for another PHP# engine than <engine version>. Require heyjordanparker/php-sharp-composer <engine version>, or install the PHP# engine the library was built for.
0 .sharp files included
