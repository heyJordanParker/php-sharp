--TEST--
An array is no operand of pow()
--FILE--
<?php
try {
    var_dump(pow([], 2));
} catch (TypeError $e) {
    echo $e->getMessage(), "\n";
}
?>
--EXPECT--
Unsupported operand types: array ** int
