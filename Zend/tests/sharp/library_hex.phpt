--TEST--
A PHP# class calls every method of Sharp.Encoding.Hex, and Hex.decode gives an Err on text that is not hexadecimal, with no warning
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';

use Demo\HexCalls;

var_dump(HexCalls::encode('abc'), HexCalls::decode('616263'));

try {
    HexCalls::decode('zz');
} catch (LogicException $error) {
    echo get_class($error), ': ', $error->getMessage(), "\n";
}

// An error handler that turns the warnings PHP reports into exceptions, as Laravel's does, still gets the library's
// Err.
set_error_handler(function (int $level, string $message): bool {
    if (!(error_reporting() & $level)) {
        return false;
    }
    throw new ErrorException($message, 0, $level);
});
try {
    HexCalls::decode('zz');
} catch (LogicException|ErrorException $error) {
    echo get_class($error), ': ', $error->getMessage(), "\n";
}
?>
--EXPECT--
string(6) "616263"
string(3) "abc"
Sharp\InvalidOperationException: `Hex.decode` reads hexadecimal text of even length, such as "0aff", and the text is not.
Sharp\InvalidOperationException: `Hex.decode` reads hexadecimal text of even length, such as "0aff", and the text is not.
