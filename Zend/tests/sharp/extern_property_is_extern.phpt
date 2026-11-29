--TEST--
Property.isExtern holds for each extern property properties() lists, and for no property the class declares or its plain PHP parent declares
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

$others = ExternProperties\Invoice::others();
var_dump(ExternProperties\Invoice::externs(), in_array('currency', $others, true), in_array('attributes', $others, true));
?>
--EXPECT--
array(2) {
  [0]=>
  string(10) "totalCents"
  [1]=>
  string(4) "note"
}
bool(true)
bool(true)
