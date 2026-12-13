--TEST--
A script compiled to the bytes opcache's file cache holds runs from them with opcache off
--EXTENSIONS--
zend_test
--INI--
opcache.enable=0
opcache.enable_cli=0
--FILE--
<?php
$bytes = zend_test_sharp_script_store(__DIR__ . '/stored_script.inc');
var_dump(is_string($bytes) && $bytes !== '');
var_dump(function_exists('stored_double'), class_exists('StoredCounter', false));
var_dump(zend_test_sharp_script_run($bytes));
var_dump(stored_double(21));
$counter = new StoredCounter(41);
var_dump($counter->next());
try {
    zend_test_sharp_script_run('not stored bytes');
} catch (Error $error) {
    echo $error->getMessage(), "\n";
}
?>
--EXPECT--
bool(true)
bool(false)
bool(false)
string(3) "ran"
int(42)
int(42)
The bytes are not a stored script
