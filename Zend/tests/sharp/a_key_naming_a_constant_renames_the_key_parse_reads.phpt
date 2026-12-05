--TEST--
A [Key] whose name argument names a constant renames the key parse reads, as the same literal written in place does, spec sections 1 and 10: a class constant and a plain PHP namespace's constant read through its import
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';
require __DIR__ . '/harness/ConstantKeys.inc';
require __DIR__ . '/ConstantKeys/Typed.sharp';
require __DIR__ . '/ConstantKeys/Spaced.sharp';
require __DIR__ . '/ConstantKeys/Reads.sharp';

use ConstantKeys\Reads;

$document = ['@type' => 'type', '@kind' => 'kind', 'word' => 'field name'];
var_dump(Reads::typed($document), Reads::spaced($document));
?>
--EXPECT--
string(4) "type"
string(4) "kind"
