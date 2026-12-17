--TEST--
A PHP# static constructor runs once, right after the statics' initial values, at the first use of a static, and a throw there makes every later use of the class's statics throw an Error that names the class and the failure
--FILE--
<?php
require __DIR__ . '/vendor/autoload.php';
use StaticConstructors\Base;
use StaticConstructors\Broken;
use StaticConstructors\Flaky;
use StaticConstructors\Journal;
use StaticConstructors\Pools;
use StaticConstructors\Rates;
use StaticConstructors\Registry;
use StaticConstructors\Ticket;

function used(string $label, callable $use): void
{
    try {
        $value = json_encode($use());
    } catch (Throwable $e) {
        $previous = $e->getPrevious();
        $value = get_class($e) . ': ' . $e->getMessage()
            . ($previous ? ' (previous ' . get_class($previous) . ': ' . $previous->getMessage() . ')' : '');
    }
    echo $label, ': ', $value, "\n";
}

used('a static method that uses no static', fn () => Rates::hello());
used('no static is used yet, so nothing ran', fn () => Journal::$lines);
used('the first use of a static', fn () => [Rates::of('EUR'), Rates::of('GBP'), Rates::of('USD')]);
used('initial values, then the static constructor', fn () => Journal::$lines);
used('it ran once', fn () => [Rates::of('EUR'), Rates::$runs]);
used('setup that fills no static', fn () => [Registry::count(), Journal::$lines]);
for ($use = 1; $use <= 3; $use++) {
    used("use $use of a class whose static constructor threw", fn () => Flaky::touch());
}
used('a write after it threw', fn () => Flaky::$hits = 5);
used('each type argument runs it once', fn () => [Pools::ofInt(), Pools::ofString(), Pools::ofInt(), Journal::$lines]);
used('a type argument whose static constructor threw', fn () => Pools::ofFloat());
used('a later use of it', fn () => Pools::ofFloat());
used('another type argument still runs', fn () => Pools::ofInt());
used(
    'new, a computed constant and a field default run no static constructor',
    fn () => [(new Ticket())->size(), Ticket::MAX, (new Ticket())->size(), array_slice(Journal::$lines, -1)],
);
used('the first use of a static runs it', fn () => [Ticket::readIssued(), array_slice(Journal::$lines, -1)]);
used('a derived class runs its base class\'s static constructor first', fn () => Broken::inherited());
used('in that order', fn () => array_slice(Journal::$lines, -2));
for ($use = 1; $use <= 2; $use++) {
    used("use $use of an inherited static after the static constructor threw", fn () => Broken::inherited());
}
used('the base class keeps its own statics', fn () => (new ReflectionProperty(Base::class, 'baseCount'))->getValue());
?>
--EXPECT--
a static method that uses no static: "hello"
no static is used yet, so nothing ran: []
the first use of a static: [92,100,100]
initial values, then the static constructor: ["initial value","static constructor"]
it ran once: [92,1]
setup that fills no static: [0,["initial value","static constructor","registered"]]
use 1 of a class whose static constructor threw: Sharp\IOException: rates are down
use 2 of a class whose static constructor threw: Sharp\InvalidOperationException: The static constructor of StaticConstructors.Flaky threw Sharp.IOException: rates are down (previous Sharp\IOException: rates are down)
use 3 of a class whose static constructor threw: Sharp\InvalidOperationException: The static constructor of StaticConstructors.Flaky threw Sharp.IOException: rates are down (previous Sharp\IOException: rates are down)
a write after it threw: Sharp\InvalidOperationException: The static constructor of StaticConstructors.Flaky threw Sharp.IOException: rates are down (previous Sharp\IOException: rates are down)
each type argument runs it once: [1,1,1,["initial value","static constructor","registered","pool","pool"]]
a type argument whose static constructor threw: Sharp\IOException: pool is full
a later use of it: Sharp\InvalidOperationException: The static constructor of StaticConstructors.Pool<float> threw Sharp.IOException: pool is full (previous Sharp\IOException: pool is full)
another type argument still runs: 1
new, a computed constant and a field default run no static constructor: [4,5,4,["pool"]]
the first use of a static runs it: [0,["ticket"]]
a derived class runs its base class's static constructor first: Sharp\IOException: broken
in that order: ["base","broken"]
use 1 of an inherited static after the static constructor threw: Sharp\InvalidOperationException: The static constructor of StaticConstructors.Broken threw Sharp.IOException: broken (previous Sharp\IOException: broken)
use 2 of an inherited static after the static constructor threw: Sharp\InvalidOperationException: The static constructor of StaticConstructors.Broken threw Sharp.IOException: broken (previous Sharp\IOException: broken)
the base class keeps its own statics: 1
