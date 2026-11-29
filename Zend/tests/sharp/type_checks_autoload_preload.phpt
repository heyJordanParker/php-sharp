--TEST--
A type check loads a class during the preload request, which preloading keeps, and a request asks the autoloader only for the classes preloading didn't load
--EXTENSIONS--
opcache
--SKIPIF--
<?php
if (PHP_OS_FAMILY == 'Windows') die('skip Preloading is not supported on Windows');
?>
--FILE--
<?php
// The server's own preload script, and the request it then serves, each naming this folder as TESTS.
$folder = sys_get_temp_dir() . '/sharp-type-checks-autoload-preload-' . getmypid();
is_dir($folder) || mkdir($folder);
file_put_contents("$folder/preload.php", "<?php const TESTS = " . var_export(__DIR__, true) . ";\n" . <<<'SCRIPT'

// The preload request runs a check of an out type argument and of a backed enum key, so each loads its class while
// opcache preloads, and keeps it. A failed check throws, and the preload fails. No function type is checked here: a
// closure a method makes during the preload request trips an assertion in the function JIT, in plain PHP too.
require TESTS . '/type_checks_autoload.inc';
Orchard\Picker::weigh(Orchard\Picker::apples());
$stock = ['ripe' => 3];
$stall = new Orchard\Stall();
$stall->stock = $stock;
SCRIPT);
file_put_contents("$folder/request.php", "<?php const TESTS = " . var_export(__DIR__, true) . ";\n" . <<<'SCRIPT'
var_dump(class_exists(Orchard\Apple::class, false), class_exists(Orchard\Ripeness::class, false));
require TESTS . '/type_checks_autoload.inc';
require TESTS . '/type_checks_autoload_rows.inc';
SCRIPT);
echo shell_exec(escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' -n ' . getenv('TEST_PHP_EXTRA_ARGS') . ' -d opcache.enable=1 -d opcache.enable_cli=1 -d opcache.optimization_level=-1'
    . ' -d ' . escapeshellarg("opcache.preload=$folder/preload.php") . ' ' . escapeshellarg("$folder/request.php") . ' 2>&1');
unlink("$folder/preload.php");
unlink("$folder/request.php");
rmdir($folder);
?>
--EXPECTF--
bool(true)
bool(true)
an out type argument: weighed
a backed enum key: 3, and $stock after the write: 3
a function type: true
an autoloader that throws: RuntimeException: The autoloader failed to load Orchard\Quince.
a class with no file: TypeError: Orchard\Picker::weigh(): Argument #1 ($harvest) must be of type Orchard.Harvest<Orchard.Fruit>, Orchard.Crate<Orchard.Medlar> given, called in %s on line %d
asked: Orchard\Tray, Orchard\Pear, Orchard\Quince, Orchard\Medlar, Orchard\Medlar
