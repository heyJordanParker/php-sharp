--TEST--
Preloading links a PHP# class header
--EXTENSIONS--
opcache
--SKIPIF--
<?php
if (PHP_OS_FAMILY == 'Windows') die('skip Preloading is not supported on Windows');
?>
--FILE--
<?php
// The server's own preload script, and the request it then serves, each naming this folder as TESTS.
$folder = sys_get_temp_dir() . '/sharp-class-header-preload-' . getmypid();
is_dir($folder) || mkdir($folder);
file_put_contents("$folder/preload.php", "<?php const TESTS = " . var_export(__DIR__, true) . ";\n" . <<<'SCRIPT'

require TESTS . '/harness/Header.inc';
require TESTS . '/harness/Traits.inc';
require TESTS . '/vendor/autoload.php';

// Preloading keeps the classes its script declares, so the script loads every file of each fixture, and, as the
// preload mago compile writes does, the trait of the anonymous classes Composer's up-front files declare.
trait_exists(Illuminate\Support\Traits\ReflectsClosures::class);
foreach (['Header', 'Traits', 'Inheritance'] as $fixture) {
    foreach (glob(TESTS . "/$fixture/*.sharp") as $file) {
        require_once $file;
    }
}
SCRIPT);
file_put_contents("$folder/request.php", "<?php const TESTS = " . var_export(__DIR__, true) . ";\n" . <<<'SCRIPT'

foreach ([new Demo\Article(), new Demo\Card()] as $object) {
    $interfaces = class_implements($object);
    ksort($interfaces);
    echo get_parent_class($object), ' ', implode(',', $interfaces), ' ', $object->link(), "\n";
}
foreach ([new Demo\Essay(), new Demo\Guide(), new Demo\Both()] as $object) {
    echo get_parent_class($object), ' ', implode(',', class_uses($object)), ' ',
        implode(',', (new ReflectionClass($object))->getTraitNames()), ' ',
        $object instanceof Demo\Both ? $object->describe() : $object->link(), "\n";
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
Lib\Document Lib\HasSlug Lib\HasSlug /articles/intro
Demo\Essay   /articles/setup
 Demo\Described\Defaults,Demo\Told\Defaults Demo\Described\Defaults,Demo\Told\Defaults described+told
