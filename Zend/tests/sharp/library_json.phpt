--TEST--
A PHP# class calls Sharp.Encoding.Json: parse<JsonValue> gives objects as maps and an Err for invalid JSON, parse<T> reads a struct and a nested struct through T's parse and gives an Err of ParseError for a bad field and for JSON that holds no object, and encode writes a Map as an object and a List as an array, a struct key through its toString(), floats with their fraction and NaN and infinity as null, and slashes and Unicode as they are, and the checker's mark on encode's parameter never reaches the code that runs
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php'; require_once __DIR__ . '/harness/Reach.php';

use Demo\JsonCalls;

var_dump(\Demo\Reach::stat(\Demo\JsonCalls::class, 'parsed', '{"a":1,"b":[true,null],"c":"x"}'));
var_dump(\Demo\Reach::stat(\Demo\JsonCalls::class, 'parsed', 'null'), \Demo\Reach::stat(\Demo\JsonCalls::class, 'parsed', '2.5'));

try {
    \Demo\Reach::stat(\Demo\JsonCalls::class, 'parsed', '{');
} catch (LogicException $error) {
    echo get_class($error), ': ', $error->getMessage(), "\n";
}

var_dump(JsonCalls::point('{"x":3}'));
$order = JsonCalls::order('{"id":7,"tags":["new","vip"],"at":{"x":2}}');
echo get_class($order), ' ', $order->id, ' ', implode(',', $order->tags), ' ', get_class($order->at), ' ', $order->at->x, "\n";
foreach (['{"x":"four"}', '{"other":1}', '3', '{'] as $json) {
    try {
        JsonCalls::point($json);
    } catch (Throwable $error) {
        echo get_class($error), ': ', $error->getMessage(), "\n";
    }
}

foreach (JsonCalls::shapes() as $json) {
    echo $json, "\n";
}
echo \Demo\Reach::stat(\Demo\JsonCalls::class, 'encode', ['plain' => [1, 2]]), "\n";

try {
    JsonCalls::untagged();
} catch (UnexpectedValueException $error) {
    echo get_class($error), ': ', $error->getMessage(), "\n";
}

// JSON has no number for NaN or infinity, so encode writes null, alone and inside a List and a Map.
foreach ([NAN, INF, -INF, [1.5, NAN, INF, -INF], ['nan' => NAN, 'up' => INF, 'down' => -INF]] as $value) {
    echo \Demo\Reach::stat(\Demo\JsonCalls::class, 'encode', $value), "\n";
}

// JsonValue reads a nested document as json_decode reads it, and refuses a part JSON can't hold by its path.
$nested = '{"a":{"b":[1,{"c":null,"d":[true,"x"]}]},"e":-2.5,"f":[]}';
var_dump(\Demo\Reach::stat(\Demo\JsonCalls::class, 'parsed', $nested) === json_decode($nested, true));
try {
    \Demo\Reach::stat(\Demo\JsonCalls::class, 'parsed', '[1e999]');
} catch (LogicException $error) {
    echo get_class($error), ': ', $error->getMessage(), "\n";
}
try {
    Sharp\Encoding\JsonValue::parse(['items' => [1, JsonCalls::point('{"x":3}')]])->unwrap();
} catch (LogicException $error) {
    echo get_class($error), ': ', $error->getMessage(), "\n";
}

// The checker's mark on encode's parameter stays out of the code that runs, where no class declares it.
var_dump((new ReflectionMethod(Sharp\Encoding\Json::class, 'encode'))->getParameters()[0]->getAttributes());
?>
--EXPECTF--
array(3) {
  ["a"]=>
  int(1)
  ["b"]=>
  array(2) {
    [0]=>
    bool(true)
    [1]=>
    NULL
  }
  ["c"]=>
  string(1) "x"
}
NULL
float(2.5)
Sharp\InvalidOperationException: Syntax error
object(Demo\JsonPoint)#%d (1) {
  ["x"]=>
  int(3)
}
Demo\JsonOrder 7 new,vip Demo\JsonPoint 2
Sharp\InvalidOperationException: x: expected int, got string 'four'
Sharp\InvalidOperationException: x: missing
Sharp\InvalidOperationException: expected Demo.JsonPoint, got int 3
Sharp\InvalidOperationException: Syntax error
{}
[]
{"counts":{},"lines":[]}
{"0":"a","1":"b"}
{"#red":1}
1.0
"a/é"
{"plain":[1,2]}
Sharp\FormatException: A JSON object key is text, and Demo\JsonPoint is not
null
null
null
[1.5,null,null,null]
{"nan":null,"up":null,"down":null}
bool(true)
Sharp\InvalidOperationException: [0]: `JsonValue.parse` reads a value JSON can hold: null, a bool, an int, a finite float, a string, or a List or Map of them, and this one holds INF.
Sharp\InvalidOperationException: ["items"][1]: `JsonValue.parse` reads a value JSON can hold: null, a bool, an int, a finite float, a string, or a List or Map of them, and this one holds Demo.JsonPoint.
array(0) {
}
