--TEST--
A generic call beside null keeps the type argument its argument fixes, so a match on its Result argument finds the Ok it holds and its result converts to the nullable type
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';
use NullContexts\Answers;

echo Answers::besideNull(), "\n";
?>
--EXPECT--
beside null: id
