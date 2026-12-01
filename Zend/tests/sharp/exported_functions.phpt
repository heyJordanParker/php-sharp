--TEST--
mago compile writes a global function for each [Export] static method of a class or a machine into .sharp/exports.php, and autoload.php's require of the file declares it before a library that declares its own only when none exists: the function passes positional and named arguments, which cross into the method's types, and returns its result
--FILE--
<?php
echo file_get_contents(__DIR__ . '/.sharp/exports.php'), "\n";

require __DIR__ . '/vendor/autoload.php';

// A library that declares the function only when none exists, as WordPress's pluggable functions do, skips its own.
if (!function_exists('sharp_test_auth_redirect')) {
    function sharp_test_auth_redirect(string $to): string { return "library $to"; }
}

var_dump(sharp_test_auth_redirect('/home'));
var_dump(sharp_test_auth_redirect(status: 301, to: '/moved'));
var_dump(sharp_test_auth_kept(['a', '', 'b']));
echo get_class(sharp_test_signal_start()), "\n";
var_dump(function_exists('plain'));
try {
    sharp_test_auth_redirect(5);
} catch (TypeError $error) {
    echo get_class($error), ': ', $error->getMessage(), "\n";
}
?>
--EXPECTF--
<?php

// mago compile writes this file, the project's exported functions. It rewrites it on every compile.

declare(strict_types=1);

function sharp_test_auth_kept(mixed ...$arguments): mixed
{
    return \Exports\Auth::kept(...$arguments);
}

function sharp_test_auth_redirect(mixed ...$arguments): mixed
{
    return \Exports\Auth::redirect(...$arguments);
}

function sharp_test_signal_start(mixed ...$arguments): mixed
{
    return \Exports\Signal::start(...$arguments);
}

string(9) "302 /home"
string(10) "301 /moved"
array(2) {
  [0]=>
  string(1) "a"
  [1]=>
  string(1) "b"
}
Exports\Signal\Red
bool(false)
TypeError: Exports\Auth::redirect(): Argument #1 ($to) must be of type string, int given%s
