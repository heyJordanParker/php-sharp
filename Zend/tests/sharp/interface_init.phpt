--TEST--
A PHP# interface states a property `{ get; init; }`, a class, a struct and an event give it, each sets it while its object is created, the interface reads it, and plain PHP sees it get-only and can't write it after creation
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';
use InterfaceInit\Boxed;
use InterfaceInit\Report;
use InterfaceInit\Sized;

echo 'set while each object is created, read through the interface: ', json_encode(Report::made()), "\n";
echo 'a copy sets it: ', json_encode(Report::copied()), "\n";
echo 'plain PHP sees the interface property get-only: ', json_encode((new ReflectionProperty(Sized::class, 'max'))->hasHook(PropertyHookType::Set)), "\n";
try {
    $boxed = new Boxed();
    $boxed->max = 9;
} catch (Error $error) {
    echo 'plain PHP writes it after creation: ', $error->getMessage(), "\n";
}
?>
--EXPECT--
set while each object is created, read through the interface: [3,1,4,5]
a copy sets it: [6,7]
plain PHP sees the interface property get-only: false
plain PHP writes it after creation: Cannot modify protected(set) property InterfaceInit\Boxed::$max from global scope
