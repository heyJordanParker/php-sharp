--TEST--
An Error of a generator joined to a text is caught
--FILE--
<?php
function g() { yield 1; }
try {
    echo "a" . g();
} catch (Error $e) {
    echo $e->getMessage(), "\n";
}
?>
--EXPECT--
Object of class Generator could not be converted to string
