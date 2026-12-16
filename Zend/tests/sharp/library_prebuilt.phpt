--TEST--
A project's PHP# code runs the standard library's List, Map, Json and Events from the compiled files PHP# ships in the library's package, and the project's compile writes no compiled file of the library
--EXTENSIONS--
zend_test
--FILE--
<?php
require __DIR__ . '/project.inc';
require __DIR__ . '/vendor/autoload.php';

use Prebuilt\Basket;

$listening = Basket::watch();
$basket = new Basket();
Sharp\Internal\drive($basket->sell('tea', 2));
Sharp\Internal\drive($basket->sell('cake', 1));
$listening = null;
Sharp\Internal\drive($basket->sell('pie', 3));
echo implode(', ', Basket::$log), "\n";
echo $basket->counted(), "\n";
$library = 'vendor/heyjordanparker/php-sharp-composer';
echo zend_test_sharp_generation_read(__DIR__, "$library/library/Sharp/Encoding/Json.sharpc") !== null ? "The project compiled the library.\n" : "The project compiled no file of the library.\n";
echo zend_test_sharp_generation_read(__DIR__ . "/$library", 'library/Sharp/Encoding/Json.sharpc') !== null ? "The library's package holds its compiled files.\n" : "The library's package holds no compiled file.\n";
?>
--EXPECT--
heard tea, watched 2, heard cake, watched 1, heard pie
{"tea":2,"cake":1,"pie":3}
The project compiled no file of the library.
The library's package holds its compiled files.
