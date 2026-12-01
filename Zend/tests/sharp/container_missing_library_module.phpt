--TEST--
Naming the standard library's module reads no file, and Sharp\Container's first module lookup reports a module file that isn't there, naming its path
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('container-missing-library-module');
Sharp\Internal\readModule("$root/vendor/heyjordanparker/php-sharp-composer/library/Sharp/Missing.sharp");
echo "named\n";
try {
    (new Sharp\Container())->get('App\Shop\Checkout');
} catch (Error $error) {
    echo get_class($error), ': ', str_replace($root, '<project>', $error->getMessage()), "\n";
}
?>
--EXPECT--
named
Error: Sharp\Internal\readModule: no module file at <project>/vendor/heyjordanparker/php-sharp-composer/library/Sharp/Missing.sharp
