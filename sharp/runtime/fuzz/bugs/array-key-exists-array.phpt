--TEST--
An array is no key
--FILE--
<?php
try {
    var_dump(array_key_exists([], [1]));
} catch (TypeError $e) {
    echo $e->getMessage(), "\n";
}
?>
--EXPECT--
Cannot access offset of type array on array
