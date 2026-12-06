--TEST--
Naming the standard library's module reads no file, and Sharp\Container's first module lookup reports a module class no autoloader finds, naming the path its file was named at
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('container-missing-library-module');
$module = "$root/vendor/heyjordanparker/php-sharp-composer/library/Sharp/Module.sharp";
rename($module, "$module.gone");
Sharp\Internal\readModule($module);
echo "named\n";
try {
    (new Sharp\Container())->get('App\Shop\Checkout');
} catch (Error $error) {
    echo get_class($error), ': ', str_replace($root, '<project>', $error->getMessage()), "\n";
}
?>
--EXPECT--
named
Error: Sharp\Internal\readModule: no module file at <project>/vendor/heyjordanparker/php-sharp-composer/library/Sharp/Module.sharp
