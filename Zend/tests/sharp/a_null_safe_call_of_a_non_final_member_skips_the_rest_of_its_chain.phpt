--TEST--
A null-safe call skips the whole rest of its chain on a null receiver, spec section 14.4, whether its member is a non-final class's method, which the compiler checks through its return type, or a final class's
--FILE--
<?php
require __DIR__ . '/harness/Chained.inc';
require __DIR__ . '/vendor/autoload.php';
use NullSafeChains\Chains;
use NullSafeChains\OpenHolder;
use NullSafeChains\SealedHolder;

echo Chains::open(null), "\n";
echo Chains::sealed(null), "\n";
echo Chains::open(new OpenHolder()), "\n";
echo Chains::sealed(new SealedHolder()), "\n";
?>
--EXPECT--
skipped
skipped
found
found
