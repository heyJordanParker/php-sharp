--TEST--
PHP# List and Map parse a value as the collection the call names, through the static parse of a nameless extension block
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

echo CollectionParse\Targets::run(), "\n";
?>
--EXPECT--
{"a":[],"b":["x"]} Ok
