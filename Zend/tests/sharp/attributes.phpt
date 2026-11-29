--TEST--
PHP# attributes on a class, its members and their parameters read through Reflection with their arguments
--FILE--
<?php

require __DIR__ . '/harness/Attributes.inc';

/** Every attribute of `$class`, its members and their parameters, one per line, as Reflection reads it. */
function describe(string $class): string
{
    $class = new ReflectionClass($class);
    $targets = ['class ' . $class->getName() => $class];
    foreach ($class->getProperties() as $property) {
        $targets['property $' . $property->getName()] = $property;
    }
    foreach ($class->getMethods() as $method) {
        $targets['method ' . $method->getName()] = $method;
        foreach ($method->getParameters() as $parameter) {
            $targets['parameter $' . $parameter->getName() . ' of ' . $method->getName()] = $parameter;
        }
    }

    $lines = '';
    foreach ($targets as $target => $reflector) {
        foreach ($reflector->getAttributes() as $attribute) {
            $lines .= "$target: {$attribute->getName()} " . json_encode($attribute->getArguments()) . "\n";
        }
    }

    return $lines;
}
require __DIR__ . '/vendor/autoload.php';

echo describe(Demo\Product::class);

$product = new Demo\Product(7);
echo $product->restock(3), "\n";

$name = (new ReflectionProperty(Demo\Product::class, 'name'))->getAttributes()[0]->newInstance();
$action = (new ReflectionMethod(Demo\Product::class, 'restock'))->getAttributes(Lib\Action::class)[0]->newInstance();
echo $name->label, ' ', $name->limit, ' ', var_export($action->write, true), ' ', $action->weight, "\n";
?>
--EXPECT--
class Demo\Product: Lib\Entity {"label":"Products","order":6}
class Demo\Product: Demo\Searchable []
class Demo\Product: Lib\Entity ["Stock"]
property $stock: Lib\Field []
property $name: Lib\Field {"label":"Name","limit":9223372036854775807}
property $id: Lib\Field {"label":null}
parameter $id of __construct: Lib\Field {"label":null}
parameter $start of __construct: Lib\Field []
method restock: Lib\Action [true,-1.5]
method restock: Demo\Retry [3]
parameter $amount of restock: Lib\Field ["amount"]
4
Name 9223372036854775807 true -1.5
