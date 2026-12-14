--TEST--
A script compiled to the bytes opcache's file cache holds runs from them with opcache off, under the name it is given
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
var_dump(zend_test_sharp_script_run($bytes, '/elsewhere/stored_script.inc'));
var_dump(stored_double(21));
$counter = new StoredCounter(41);
var_dump($counter->next());
var_dump((new ReflectionFunction('stored_double'))->getFileName());
var_dump((new ReflectionClass('StoredCounter'))->getFileName());
try {
    zend_test_sharp_script_run('not stored bytes', '/elsewhere/other.inc');
} catch (Error $error) {
    echo $error->getMessage(), "\n";
}
?>
--EXPECT--
bool(true)
bool(false)
bool(false)
string(28) "/elsewhere/stored_script.inc"
int(42)
int(42)
string(28) "/elsewhere/stored_script.inc"
string(28) "/elsewhere/stored_script.inc"
The bytes are not a stored script
