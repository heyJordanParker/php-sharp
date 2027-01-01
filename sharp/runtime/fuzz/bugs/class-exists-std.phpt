--TEST--
stdClass is a class
--FILE--
<?php
var_dump(class_exists("stdClass"), get_class_methods("stdClass"), class_implements("stdClass"));
?>
--EXPECT--
bool(true)
array(0) {
}
array(0) {
}
