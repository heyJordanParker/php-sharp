--TEST--
A PHP# class overrides a PHP# parent's override: untyped where Eloquent's Model, the plain PHP root, is untyped, typed where it is typed
--FILE--
<?php

require __DIR__ . '/vendor/autoload.php';

// Each order is made twice, so the JIT variants compile the methods before the second run.
for ($run = 0; $run < 2; $run++) {
    $order = new Rush\RushOrder();
    echo $order->getTable(), ' fills ', implode(',', $order->getFillable()), ' | ', $order->tableName(), "\n";
}

// An override runs untyped when a declaration up to the plain PHP root runs untyped, and keeps its type over a typed root.
foreach ([Illuminate\Database\Eloquent\Model::class, Rush\Order::class, Rush\RushOrder::class] as $class) {
    foreach (['table', 'refreshes'] as $name) {
        $property = new ReflectionProperty($class, $name);
        echo $class, '::', $name, ' hasType: ', var_export($property->hasType(), true), $property->hasType() ? " ({$property->getType()})" : '', "\n";
    }
}
?>
--EXPECT--
rush_orders fills  | rush_orders
rush_orders fills  | rush_orders
Illuminate\Database\Eloquent\Model::table hasType: false
Illuminate\Database\Eloquent\Model::refreshes hasType: true (array)
Rush\Order::table hasType: false
Rush\Order::refreshes hasType: true (array)
Rush\RushOrder::table hasType: false
Rush\RushOrder::refreshes hasType: true (array)
