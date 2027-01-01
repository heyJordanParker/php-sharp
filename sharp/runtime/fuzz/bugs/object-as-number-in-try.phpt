--TEST--
An object in a joined string is an Error the try around it catches
--FILE--
<?php
try {
    $x = 2 * ("a" . new stdClass);
} catch (Error $e) {
    echo $e->getMessage(), "\n";
}
?>
--EXPECT--
Object of class stdClass could not be converted to string
