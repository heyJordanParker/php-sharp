--TEST--
PHP# sets each static whose initial value isn't constant in every request, also for a class opcache preloads, whose preload loads the standard library through the Composer autoloader, as a program does, spec section 27
--EXTENSIONS--
opcache
--SKIPIF--
<?php
if (PHP_OS_FAMILY == 'Windows') die('skip Preloading is not supported on Windows');
?>
--FILE--
<?php
// The server's own preload script, and the request it then serves, each naming this folder as TESTS.
$folder = sys_get_temp_dir() . '/sharp-preloaded-' . getmypid();
is_dir($folder) || mkdir($folder);
file_put_contents("$folder/preload.php", "<?php const TESTS = " . var_export(__DIR__, true) . ";\n" . <<<'SCRIPT'
// A server's own preload script, which its php.ini names in opcache.preload: the Composer autoloader first, which loads
// the standard library as a program's start does, then each type an anonymous class of a file it loads up front names,
// then each file. The fixture folder's own preload.php also requires files whose parents only a test harness declares.
require TESTS . '/.sharp/autoload.php';
trait_exists('Illuminate\Support\Traits\ReflectsClosures');
require TESTS . '/Lib/Words.sharp';
require TESTS . '/Preloaded/Registry.sharp';
SCRIPT);
file_put_contents("$folder/request.php", "<?php const TESTS = " . var_export(__DIR__, true) . ";\n" . <<<'SCRIPT'
require TESTS . '/.sharp/autoload.php';

// Preloading declared the class before this request, which never ran the file that declares it.
var_dump(class_exists(Preloaded\Registry::class, false));
echo Preloaded\Registry::total(), ' ', Preloaded\Registry::$label, "\n";
SCRIPT);
echo shell_exec(escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' -n ' . getenv('TEST_PHP_EXTRA_ARGS') . ' -d opcache.enable=1 -d opcache.enable_cli=1'
    . ' -d ' . escapeshellarg("opcache.preload=$folder/preload.php") . ' ' . escapeshellarg("$folder/request.php") . ' 2>&1');
unlink("$folder/preload.php");
unlink("$folder/request.php");
rmdir($folder);
?>
--EXPECT--
bool(true)
7 READY
