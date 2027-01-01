--TEST--
A reference into an int is an Error the try catches
--FILE--
<?php
$a = 1;
$b = 5;
try {
    $b["y"] = &$a;
} catch (Error $e) {
    echo $e->getMessage(), "\n";
}
?>
--EXPECT--
Cannot use a scalar value as an array
