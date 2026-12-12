--TEST--
PHP# calls any expression that gives a function and a static field holding one, gives each loop pass its own captured variable, and runs the value of a collection method, an extension method and a plain PHP function, a collection's on the collection as it was, and passes function values to plain PHP callbacks with their parameters' names and types, and a setter stores the pure function its `uses none` parameter takes
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php'; require_once __DIR__ . '/harness/Reach.inc';

/** Each parameter of `$callback` as a container that resolves callbacks by reflection reads it. */
function described(Closure $callback): string
{
    return implode(', ', array_map(
        fn (ReflectionParameter $parameter): string => trim($parameter->getType() . ' $' . $parameter->getName()),
        (new ReflectionFunction($callback))->getParameters(),
    ));
}

/** Each row runs one rule of spec section 14 on the functions its PHP# code made, the second of two runs, so the JIT has compiled the code it runs. */
function function_values(): array
{
    $values = new Demo\FunctionValues();
    $rows = [];
    for ($run = 0; $run < 2; $run++) {
        $rows = [
            ...\Demo\Reach::call($values, 'calls', 'missing', 'negate'),
            $values->forOfPasses(),
            $values->forCounterPasses(),
            $values->forCounterChangedByALambda(),
            ...\Demo\Reach::call($values, 'methodValues', 'coffee'),
            $values->nestedCounterPasses(),
            ...\Demo\Reach::call($values, 'crossings'),
            ...array_map(described(...), \Demo\Reach::call($values, 'described')),
            $values->storedRate(),
        ];
    }

    return $rows;
}

foreach (function_values() as $index => $row) {
    echo $index, ': ', json_encode($row), "\n";
}
?>
--EXPECT--
0: 6
1: 10
2: -5
3: null
4: 20
5: 10
6: 25
7: 5
8: 15
9: 4
10: 15
11: 21
12: "hi!"
13: [10,20,30]
14: [0,2,3]
15: [1,3,5]
16: [1,3,5]
17: false
18: 2
19: false
20: [2]
21: "a"
22: "HEY!"
23: ["A","B"]
24: [1,2]
25: [0,2,10,12,30,32]
26: 8
27: 13
28: 4
29: "string $tail"
30: "int $value"
31: "string $key"
32: 20
