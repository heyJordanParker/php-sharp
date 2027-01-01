--TEST--
An object PHP can not print as text raises one Error, not an endless chain of them
--FILE--
<?php
try {
    sprintf("%s%s", new stdClass, new stdClass);
} catch (Error $e) {
    echo $e->getMessage(), "\n";
}
?>
--EXPECT--
Object of class stdClass could not be converted to string
