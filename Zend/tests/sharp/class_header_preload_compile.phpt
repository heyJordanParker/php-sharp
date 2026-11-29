--TEST--
Preloading links a PHP# class header that opcache_compile_file compiled
--EXTENSIONS--
opcache
--SKIPIF--
<?php
if (PHP_OS_FAMILY == 'Windows') die('skip Preloading is not supported on Windows');
?>
--FILE--
<?php
// The server's own preload script, and the request it then serves, each naming this folder as TESTS.
$folder = sys_get_temp_dir() . '/sharp-class-header-preload-compile-' . getmypid();
is_dir($folder) || mkdir($folder);
file_put_contents("$folder/preload.php", "<?php const TESTS = " . var_export(__DIR__, true) . ";\n" . <<<'SCRIPT'

require TESTS . '/harness/Header.inc';
foreach (glob(TESTS . '/Header/*.sharp') as $file) {
    opcache_compile_file($file);
}
SCRIPT);
file_put_contents("$folder/request.php", "<?php const TESTS = " . var_export(__DIR__, true) . ";\n" . <<<'SCRIPT'

foreach ([new Demo\Article(), new Demo\Card()] as $object) {
    $interfaces = class_implements($object);
    ksort($interfaces);
    echo get_parent_class($object), ' ', implode(',', $interfaces), ' ', $object->link(), "\n";
}
SCRIPT);
echo shell_exec(escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' -n ' . getenv('TEST_PHP_EXTRA_ARGS') . ' -d opcache.enable=1 -d opcache.enable_cli=1 -d opcache.optimization_level=-1'
    . ' -d ' . escapeshellarg("opcache.preload=$folder/preload.php") . ' ' . escapeshellarg("$folder/request.php") . ' 2>&1');
unlink("$folder/preload.php");
unlink("$folder/request.php");
rmdir($folder);
?>
--EXPECT--
Lib\Record Demo\Linkable,Lib\Named /article
Lib\Shelf Demo\Linkable,Lib\Named /card
