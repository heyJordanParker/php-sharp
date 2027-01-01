--TEST--
bcpow() refuses an exponent it can not finish
--FILE--
<?php
try {
    bcpow("614.5", "9223372036854775807", 2);
} catch (ValueError $e) {
    echo $e->getMessage(), "\n";
}
?>
--EXPECT--
bcpow(): Argument #2 ($exponent) exponent is too large, the number of digits overflowed
