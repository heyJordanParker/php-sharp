--TEST--
A PHP# class calls every method of Sharp.Encoding.Base64, and Base64.decode gives an Err on text that is not base64
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

use Demo\Base64Calls;

var_dump(Base64Calls::encode('Hello'), Base64Calls::decode('SGVsbG8='));
var_dump(Base64Calls::encode(''), Base64Calls::decode(''));

try {
    Base64Calls::decode('@@');
} catch (LogicException $error) {
    echo get_class($error), ': ', $error->getMessage(), "\n";
}
?>
--EXPECT--
string(8) "SGVsbG8="
string(5) "Hello"
string(0) ""
string(0) ""
Sharp\InvalidOperationException: `Base64.decode` reads base64 text, such as "aGk=", and the text is not.
