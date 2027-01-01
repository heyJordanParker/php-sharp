--TEST--
array_diff() of an object that is no text says so
--FILE--
<?php
try {
    array_diff([new stdClass], [1]);
} catch (Error $e) {
    echo $e->getMessage(), "\n";
}
?>
--EXPECT--
Object of class stdClass could not be converted to string
