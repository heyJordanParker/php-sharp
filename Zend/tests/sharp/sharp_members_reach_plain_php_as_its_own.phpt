--TEST--
A PHP# member reaches plain PHP as plain PHP's own does: a Map property overriding a plain parent's untyped array property keeps the parent's storage, the PHP array the parent reads, a Map method overriding a plain parent's array method keeps the parent's PHP signature, so its class loads and gives the PHP array through the parent and the child, while PHP# reads the Map, and reflection gives a computed property one get hook and a property with a private set none
--FILE--
<?php
require __DIR__ . '/harness/Checker.inc';
require __DIR__ . '/vendor/autoload.php';

$invoice = new Departures\Invoice();
echo json_encode($invoice->getCasts()), "\n";
$invoice->cast('sent', 'datetime');
echo json_encode($invoice->getCasts()), ' ', $invoice->castOf('sent'), "\n";

function errorsOf(Lib\Checker $checker): array
{
    return $checker->errors();
}
$form = new Departures\Form();
echo $form->report(), ' ', json_encode(errorsOf($form)), ' ', json_encode($form->merged(['b' => '2'])), "\n";
echo $form->count($form), ' ', (new ReflectionMethod(Departures\Form::class, 'errors'))->getReturnType(), "\n";

foreach (['result', 'count'] as $name) {
    $property = new ReflectionProperty(Departures\Counter::class, $name);
    echo $name, ': [', implode(', ', array_keys($property->getHooks())), "]\n";
}
?>
--EXPECT--
{"id":"int","paid":"bool"}
{"id":"int","paid":"bool","sent":"datetime"} datetime
{"name":["required"]} {"a":"1","b":"2"} {"name":["required"]} {"a":"1","b":"2"}
4 array
result: [get]
count: []
