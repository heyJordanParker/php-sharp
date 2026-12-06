--TEST--
Two calls of Class<T>.methods() on one class value give the same Method objects, spec section 25
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

var_dump(App\Shop\Kept::sameFirstMethod());
?>
--EXPECT--
bool(true)
