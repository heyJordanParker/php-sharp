--TEST--
implode() of an object that is no text says so
--FILE--
<?php
try {
    implode(",", [new stdClass]);
} catch (Error $e) {
    echo $e->getMessage(), "\n";
}
?>
--EXPECT--
Object of class stdClass could not be converted to string
