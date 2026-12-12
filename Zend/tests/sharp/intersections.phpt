--TEST--
An intersection parameter, property, pattern and local take a value of every type the intersection joins, a plain PHP object included, a union holds an intersection with or without parentheses, and plain PHP that passes a value of one of them gets a TypeError
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php'; require_once __DIR__ . '/harness/Reach.inc';
use Intersections\Billable;
use Intersections\Desk;
use Intersections\Parcel;
use Intersections\Shippable;

// Plain PHP classes: one is both types, and one is only Shippable.
final class PlainBoth implements Shippable, Billable
{
    public function weight(): int { return 4; }
    public function amount(): int { return 5; }
}

final class PlainShippable implements Shippable
{
    public function weight(): int { return 6; }
}

function row(string $case, Closure $run): void
{
    try {
        $result = json_encode($run());
    } catch (TypeError $error) {
        $result = 'TypeError: ' . $error->getMessage();
    }
    echo $case, ': ', $result, "\n";
}

// Each row runs twice, so the JIT runs compile the methods before the second run.
$desk = new Desk();
for ($run = 0; $run < 2; $run++) {
    row('a PHP# class that is both, as a parameter', fn () => $desk->cost(new Parcel()));
    row('a plain PHP class that is both, as a parameter', fn () => $desk->cost(new PlainBoth()));
    row('a plain PHP class that is only Shippable, as a parameter', fn () => $desk->cost(new PlainShippable()));
    row('a plain PHP class that is both, as a property', function () use ($desk) {
        $desk->last = new PlainBoth();
        return $desk->last::class;
    });
    row('a plain PHP class that is only Shippable, as a property', function () use ($desk) {
        $desk->last = new PlainShippable();
        return $desk->last::class;
    });
    row('null, as the nullable property', function () use ($desk) {
        $desk->last = null;
        return $desk->last;
    });
    row('as, of a value that is both and of one that is not', fn () => [\Intersections\Reach::call($desk, 'keep', new PlainBoth())::class, \Intersections\Reach::call($desk, 'keep', new PlainShippable())::class]);
    row('is, of a value that is both and of one that is not', fn () => [\Intersections\Reach::call($desk, 'test', new PlainBoth()), \Intersections\Reach::call($desk, 'test', new PlainShippable())]);
    row('a local of the intersection', fn () => $desk->local());
    row('the type reflection reports', fn () => (string) (new ReflectionMethod(Desk::class, 'cost'))->getParameters()[0]->getType());
    row('a union that holds an intersection, as a parameter', fn () => [$desk->sort(new PlainBoth()), $desk->sort($desk), $desk->grouped(new Parcel())]);
    row('a plain PHP class that is only Shippable, as the union', fn () => $desk->sort(new PlainShippable()));
    row('is, of the union that holds an intersection', fn () => [\Intersections\Reach::call($desk, 'either', new PlainBoth()), \Intersections\Reach::call($desk, 'either', $desk), \Intersections\Reach::call($desk, 'either', new PlainShippable())]);
    row('the union type reflection reports', fn () => [(string) (new ReflectionMethod(Desk::class, 'sort'))->getParameters()[0]->getType(), (string) (new ReflectionMethod(Desk::class, 'grouped'))->getParameters()[0]->getType()]);
}
?>
--EXPECTF--
a PHP# class that is both, as a parameter: 60
a plain PHP class that is both, as a parameter: 20
a plain PHP class that is only Shippable, as a parameter: TypeError: Intersections\Desk::cost(): Argument #1 ($item) must be of type Intersections\Shippable&Intersections\Billable, PlainShippable given, called in %s on line %d
a plain PHP class that is both, as a property: "PlainBoth"
a plain PHP class that is only Shippable, as a property: TypeError: Cannot assign PlainShippable to property Intersections\Desk::$last of type (Intersections\Shippable&Intersections\Billable)|null
null, as the nullable property: null
as, of a value that is both and of one that is not: ["PlainBoth","Intersections\\Parcel"]
is, of a value that is both and of one that is not: ["both 9","not both"]
a local of the intersection: 30
the type reflection reports: "Intersections\\Shippable&Intersections\\Billable"
a union that holds an intersection, as a parameter: ["both","desk","both"]
a plain PHP class that is only Shippable, as the union: TypeError: Intersections\Desk::sort(): Argument #1 ($item) must be of type (Intersections\Shippable&Intersections\Billable)|Intersections\Desk, PlainShippable given, called in %s on line %d
is, of the union that holds an intersection: [true,true,false]
the union type reflection reports: ["(Intersections\\Shippable&Intersections\\Billable)|Intersections\\Desk","(Intersections\\Shippable&Intersections\\Billable)|Intersections\\Desk"]
a PHP# class that is both, as a parameter: 60
a plain PHP class that is both, as a parameter: 20
a plain PHP class that is only Shippable, as a parameter: TypeError: Intersections\Desk::cost(): Argument #1 ($item) must be of type Intersections\Shippable&Intersections\Billable, PlainShippable given, called in %s on line %d
a plain PHP class that is both, as a property: "PlainBoth"
a plain PHP class that is only Shippable, as a property: TypeError: Cannot assign PlainShippable to property Intersections\Desk::$last of type (Intersections\Shippable&Intersections\Billable)|null
null, as the nullable property: null
as, of a value that is both and of one that is not: ["PlainBoth","Intersections\\Parcel"]
is, of a value that is both and of one that is not: ["both 9","not both"]
a local of the intersection: 30
the type reflection reports: "Intersections\\Shippable&Intersections\\Billable"
a union that holds an intersection, as a parameter: ["both","desk","both"]
a plain PHP class that is only Shippable, as the union: TypeError: Intersections\Desk::sort(): Argument #1 ($item) must be of type (Intersections\Shippable&Intersections\Billable)|Intersections\Desk, PlainShippable given, called in %s on line %d
is, of the union that holds an intersection: [true,true,false]
the union type reflection reports: ["(Intersections\\Shippable&Intersections\\Billable)|Intersections\\Desk","(Intersections\\Shippable&Intersections\\Billable)|Intersections\\Desk"]
