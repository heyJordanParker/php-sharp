--TEST--
serialize() of two generators raises one Exception
--FILE--
<?php
function g() { yield 1; }
try {
    serialize([g(), g()]);
} catch (Exception $e) {
    echo $e->getMessage(), "\n";
}
?>
--EXPECT--
Serialization of 'Generator' is not allowed
