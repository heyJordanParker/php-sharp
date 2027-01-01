--TEST--
An array is not incremented
--FILE--
<?php
$a = [];
try {
    $a++;
} catch (TypeError $e) {
    echo $e->getMessage(), "\n";
}
?>
--EXPECT--
Cannot increment array
