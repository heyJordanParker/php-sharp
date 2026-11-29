--TEST--
PHP# fields, properties, computed properties, constants, named constructors and methods written without an access modifier are private
--FILE--
<?php

require __DIR__ . '/vendor/autoload.php';

use Defaults\Counter;

echo Counter::make()->total(), "\n";

$counter = new Counter(5);
foreach (['count', 'views', 'size'] as $name) {
    echo $name, ' private: ', var_export((new ReflectionProperty(Counter::class, $name))->isPrivate(), true), "\n";
}
echo 'MAX private: ', var_export((new ReflectionClassConstant(Counter::class, 'MAX'))->isPrivate(), true), "\n";
echo 'empty private: ', var_export((new ReflectionMethod(Counter::class, 'empty'))->isPrivate(), true), "\n";
echo 'bonus private: ', var_export((new ReflectionMethod(Counter::class, 'bonus'))->isPrivate(), true), "\n";

$reads = [
    fn () => $counter->views,
    fn () => $counter->size,
    fn () => Counter::MAX,
    fn () => Counter::empty(),
    fn () => $counter->bonus(),
];
foreach ($reads as $read) {
    try {
        $read();
    } catch (Error $error) {
        echo $error->getMessage(), "\n";
    }
}
--EXPECT--
11
count private: true
views private: true
size private: true
MAX private: true
empty private: true
bonus private: true
Cannot access private property Defaults\Counter::$views
Cannot access private property Defaults\Counter::$size
Cannot access private constant Defaults\Counter::MAX
Call to private method Defaults\Counter::empty() from global scope
Call to private method Defaults\Counter::bonus() from global scope
