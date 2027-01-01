--TEST--
An object that is no ArrayAccess has no offsets
--FILE--
<?php
$o = new stdClass;
try {
    $o["a"] = 1;
} catch (Error $e) {
    echo $e->getMessage(), "\n";
}
?>
--EXPECT--
Cannot use object of type stdClass as array
