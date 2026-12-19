--TEST--
Naming the standard library's module reads no file, and Sharp\Container's first module lookup reports a module class no autoloader finds, naming the path its file was named at
--FILE--
<?php
require __DIR__ . '/Container.inc';

$library = copy_library(sys_get_temp_dir() . '/sharp-test-container-missing-library-module-library-' . getmypid());
$root = container_project('container-missing-library-module');
$module = "$library/library/Sharp/Module.sharp";
rename($module, "$module.gone");
Sharp\Internal\readModule($module);
echo "named\n";
try {
    (new Sharp\Container())->get('App\Shop\Checkout');
} catch (Error $error) {
    echo get_class($error), ': ', str_replace($root, '<project>', $error->getMessage()), "\n";
}
remove_project(dirname($library));
?>
--EXPECT--
named
CompileError: library/Sharp/InvalidOperationException.sharp is out of date (library/Sharp/Module.sharp changed). Run vendor/bin/sharp build.
