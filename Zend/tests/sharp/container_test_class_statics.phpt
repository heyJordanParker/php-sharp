--TEST--
A test's end gives each static of a PHP# class the value it had before a test used it, whether a constant, code or a static constructor gave it, and plain PHP's statics stay
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('container-test-class-statics', [
    'app/Shop/Counts.sharp' => <<<'SHARP'
namespace App.Shop;

public class Counts
{
    private static int number = 0;

    private static List<int> numbers = [1];

    private static Map<string, int> names = ["a": 1];

    private static int worked = Counts.work();

    private static int work() => 20;

    public static string next(string name)
    {
        Counts.number += 1;
        Counts.numbers.add(2);
        Counts.names[name] = 2;
        Counts.worked += 1;

        return `${Counts.number} ${Counts.numbers.count()} ${Counts.names.count()} ${Counts.worked}`;
    }
}
SHARP,
    'app/Shop/Rates.sharp' => <<<'SHARP'
namespace App.Shop;

public class Rates
{
    private static int rate = 1;

    static Rates()
    {
        Rates.rate = 5;
    }

    public static int next()
    {
        Rates.rate += 1;

        return Rates.rate;
    }
}
SHARP,
    'tests/Shop/CountsTest.sharp' => <<<'SHARP'
namespace App.Shop;

import Sharp.Testing.Expect;
import Sharp.Testing.Test;

public class CountsTest
{
    [Test]
    public void counts() { Expect.that(Counts.next("b") == ""); Expect.that(Rates.next() == 0); }
}
SHARP,
]);
require "$root/tests/Shop/CountsTest.sharp";

class Plain
{
    public static int $number = 0;
}

for ($run = 1; $run <= 3; $run++) {
    Sharp\Internal\startTest(App\Shop\CountsTest::class);
    echo App\Shop\Counts::next('b'), ' | ', App\Shop\Counts::next('b'), ' | ', App\Shop\Rates::next(), ' | ', ++Plain::$number, "\n";
    Sharp\Internal\endTest();
}

// A test that could not start never ends, and the next one still starts anew.
Sharp\Internal\startTest(App\Shop\CountsTest::class);
App\Shop\Counts::next('b');
Sharp\Internal\startTest(App\Shop\CountsTest::class);
echo App\Shop\Counts::next('b'), "\n";
?>
--EXPECT--
1 2 2 21 | 2 3 2 22 | 6 | 1
1 2 2 21 | 2 3 2 22 | 6 | 2
1 2 2 21 | 2 3 2 22 | 6 | 3
1 2 2 21
