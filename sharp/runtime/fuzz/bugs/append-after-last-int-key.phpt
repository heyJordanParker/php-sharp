--TEST--
No key follows PHP_INT_MAX
--FILE--
<?php
$a = [PHP_INT_MAX => 1];
try {
    $a[] = 2;
} catch (Error $e) {
    echo $e->getMessage(), "\n";
}
echo count($a), "\n";
?>
--EXPECT--
Cannot add element to the array as the next element is already occupied
1
