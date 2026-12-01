--TEST--
A null-safe chain through extern properties skips its rest when its receiver is null, spec section 14.4, and a non-null extern property that __get gives null for throws TypeError where it enters PHP#, spec section 14.3
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

var_export((new Repro\Outer(null))->address);
echo "\n";
try {
    (new Repro\Outer(new Repro\Inner(null)))->address;
} catch (TypeError $error) {
    echo get_class($error), ': ', $error->getMessage(), "\n";
}
var_export((new Repro\Outer(new Repro\Inner(new Repro\Email('ada@example.com'))))->address);
echo "\n";
?>
--EXPECT--
NULL
TypeError: Repro.Inner.email: Return value must be of type Repro.Email, null returned
'ada@example.com'
