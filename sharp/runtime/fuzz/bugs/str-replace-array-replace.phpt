--TEST--
An array replaces no single text
--FILE--
<?php
try {
    echo str_replace("a", ["b"], "abc"), "\n";
} catch (TypeError $e) {
    echo $e->getMessage(), "\n";
}
?>
--EXPECT--
str_replace(): Argument #2 ($replace) must be of type string when argument #1 ($search) is a string
