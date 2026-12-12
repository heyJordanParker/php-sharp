--TEST--
The parse of a backed struct and of a final class, found through methods() and bound with createInvoker to a function type with no uses, each parses its input: a struct has no effects, spec sections 10 and 29
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';
require_once __DIR__ . '/harness/Reach.inc';

use App\Probe\ParsedThrough;

foreach (['userId', 'money'] as $name) {
    echo $name, ': ';
    try {
        echo get_class(\App\Probe\Reach::stat(ParsedThrough::class, $name)), "\n";
    } catch (Throwable $error) {
        echo get_class($error), ': ', $error->getMessage(), "\n";
    }
}
?>
--EXPECT--
userId: Sharp\Result\Ok
money: Sharp\Result\Ok
