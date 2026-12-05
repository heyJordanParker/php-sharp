--TEST--
A [Key(omitNull: …)] whose argument names a bool constant leaves the field out of the encoding while it is null, as omitNull: true written in place does, spec sections 1 and 10
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';
require __DIR__ . '/ConstantKeys/Omitted.sharp';
require __DIR__ . '/ConstantKeys/Reads.sharp';

use ConstantKeys\Reads;

echo Reads::omitted(null), "\n";
echo Reads::omitted('fragile'), "\n";
?>
--EXPECT--
{"name":"box"}
{"name":"box","note":"fragile"}
