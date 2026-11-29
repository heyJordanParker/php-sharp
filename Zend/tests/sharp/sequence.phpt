--TEST--
Sharp\Internal\Sequence reads its source only as far as toList or a loop asks, numbers toList from 0, and gives a Sequence back from from
--FILE--
<?php

namespace {
    function attempt(callable $call): void
    {
        try {
            var_dump($call());
        } catch (Throwable $e) {
            echo get_class($e), ': ', $e->getMessage(), ' in ', basename($e->getFile()), ' on line ', $e->getLine(), "\n";
        }
    }

    final class Row
    {
        public function __construct(public bool $paid, public string $number)
        {
        }
    }

    final class Reads
    {
        public int $count = 0;
    }

    function rows(int $count, int $paidEvery, Reads $reads): Generator
    {
        for ($number = 1; $number <= $count; $number++) {
            $reads->count++;
            yield new Row($number % $paidEvery === 0, "n$number");
        }
    }

    function numbers(int $last): Generator
    {
        for ($number = 1; $number <= $last; $number++) {
            echo "yield $number\n";
            yield "n$number" => $number;
        }
    }

    function failing(): Generator
    {
        for ($number = 1; $number <= 5; $number++) {
            yield $number;
        }
        throw new RuntimeException('The source failed after 5 rows');
    }

    function delegate(Sharp\Internal\Sequence $sequence): Generator
    {
        yield from $sequence;
    }

    final class Cursor implements IteratorAggregate
    {
        public function getIterator(): Iterator
        {
            return new ArrayIterator(['x' => 7, 'y' => 8, 'z' => 9]);
        }
    }

    function listed(array $list): string
    {
        return json_encode(array_keys($list)) . ' => ' . json_encode(array_values($list));
    }

    for ($round = 0; $round < 100; $round++) {
        ob_start();

        foreach ([1, 2] as $paidEvery) {
            $reads = new Reads();
            $chain = \Sharp\Internal\Sequence::from(rows(10000, $paidEvery, $reads))
                ->filter(fn ($o) => $o->paid)
                ->map(fn ($o) => $o->number)
                ->take(100);
            echo "built, $reads->count rows read\n";
            $numbers = $chain->toList();
            echo count($numbers), " numbers from $reads->count of 10000 rows, ", $numbers[0], " to ", $numbers[99], "\n";
        }

        $broken = \Sharp\Internal\Sequence::from(failing())->map(fn (int $number): int => $number * 10);
        echo "built a chain over a failing source\n";
        attempt(fn () => $broken->toList());
        attempt(function (): void {
            foreach (\Sharp\Internal\Sequence::from(failing())->filter(fn (int $number): bool => true) as $value) {
                echo "$value\n";
            }
        });
        attempt(fn () => listed(\Sharp\Internal\Sequence::from(failing())->take(5)->toList()));

        $chain = \Sharp\Internal\Sequence::from(numbers(10))
            ->filter(function (int $number): bool {
                echo "filter $number\n";
                return $number % 2 === 0;
            })
            ->map(function (int $number): int {
                echo "map $number\n";
                return $number * 10;
            })
            ->take(3);
        echo "built\n";
        attempt(fn () => listed($chain->toList()));

        attempt(fn () => listed(\Sharp\Internal\Sequence::from([5 => 1, 'a' => 2, 7 => 3, 'b' => 4])->toList()));
        attempt(fn () => listed(\Sharp\Internal\Sequence::from([5 => 1, 'a' => 2, 7 => 3, 'b' => 4])
            ->filter(fn (int $number): bool => $number > 1)
            ->map(fn (int $number): int => $number * 2)
            ->take(2)
            ->toList()));
        attempt(fn () => listed(\Sharp\Internal\Sequence::from((function (): Generator {
            yield 'a' => 1;
            yield 'k' => 2;
            yield 'k' => 3;
            yield 9 => 4;
        })())->toList()));
        attempt(fn () => listed(\Sharp\Internal\Sequence::from(new Cursor())->filter(fn (int $number): bool => $number > 7)->toList()));
        $again = \Sharp\Internal\Sequence::from(['x' => 1, 'y' => 2]);
        attempt(fn () => listed($again->toList()));
        attempt(fn () => listed($again->toList()));

        foreach (\Sharp\Internal\Sequence::from(numbers(5))->map(fn (int $number): int => $number * 2)->take(3) as $key => $value) {
            echo "$key => $value\n";
        }
        $tens = \Sharp\Internal\Sequence::from([1, 2, 3])->map(fn (int $number): int => $number * 10);
        foreach ($tens as $outer) {
            $inner = [];
            foreach ($tens as $value) {
                $inner[] = $value;
            }
            echo "$outer: ", implode(',', $inner), "\n";
        }
        foreach (delegate(\Sharp\Internal\Sequence::from(numbers(5))->take(3)) as $key => $value) {
            echo "$key => $value\n";
        }
        attempt(fn () => listed(iterator_to_array(\Sharp\Internal\Sequence::from(['a' => 1, 'b' => 2])->getIterator())));
        attempt(fn () => get_class(\Sharp\Internal\Sequence::from([])->getIterator()));

        $even = \Sharp\Internal\Sequence::from([1, 2, 3, 4])->filter(fn (int $number): bool => $number % 2 === 0);
        var_dump(\Sharp\Internal\Sequence::from($even) === $even);
        attempt(fn () => listed(\Sharp\Internal\Sequence::from($even)->map(fn (int $number): int => $number * 10)->toList()));

        attempt(fn () => listed(\Sharp\Internal\Sequence::from(numbers(3))
            ->map(function (int $number): int {
                echo "map $number\n";
                return $number;
            })
            ->take(0)
            ->toList()));
        attempt(fn () => \Sharp\Internal\Sequence::from([1])->take(-1));

        attempt(fn () => \Sharp\Internal\Sequence::from([1, 2])
            ->filter(fn (int $number): bool => throw new LogicException("filter $number"))
            ->toList());
        attempt(fn () => \Sharp\Internal\Sequence::from([1, 2])
            ->map(fn (int $number): int => throw new LogicException("map $number"))
            ->toList());

        $once = \Sharp\Internal\Sequence::from(numbers(2))->map(fn (int $number): int => $number);
        attempt(fn () => listed($once->toList()));
        attempt(fn () => listed($once->toList()));

        attempt(fn () => new Sharp\Internal\Sequence());
        attempt(fn () => (new ReflectionClass(Sharp\Internal\Sequence::class))->newInstanceWithoutConstructor());
        attempt(fn () => clone \Sharp\Internal\Sequence::from([]));
        attempt(fn () => serialize(\Sharp\Internal\Sequence::from([])));
        attempt(fn () => unserialize('O:23:"Sharp\Internal\Sequence":0:{}'));
        attempt(function (): void {
            \Sharp\Internal\Sequence::from([])->extra = 1;
        });
        attempt(fn () => \Sharp\Internal\Sequence::from([])->filter('is_int'));

        $output = ob_get_clean();
    }

    echo $output;

    $sequence = \Sharp\Internal\Sequence::from([1, 2]);
    $sequence = $sequence->filter(function (int $number) use (&$sequence): bool {
        return $sequence !== null;
    });
    $kept = WeakReference::create($sequence);
    unset($sequence);
    var_dump($kept->get() instanceof Sharp\Internal\Sequence);
    gc_collect_cycles();
    var_dump($kept->get());

    $generator = delegate(\Sharp\Internal\Sequence::from([1, 2])->map(function (int $number) use (&$generator): int {
        return $number;
    }));
    $generator->current();
    $kept = WeakReference::create($generator);
    unset($generator);
    var_dump($kept->get() instanceof Generator);
    gc_collect_cycles();
    var_dump($kept->get());
}
?>
--EXPECT--
built, 0 rows read
100 numbers from 100 of 10000 rows, n1 to n100
built, 0 rows read
100 numbers from 200 of 10000 rows, n2 to n200
built a chain over a failing source
RuntimeException: The source failed after 5 rows in sequence.php on line 46
1
2
3
4
5
RuntimeException: The source failed after 5 rows in sequence.php on line 46
string(26) "[0,1,2,3,4] => [1,2,3,4,5]"
built
yield 1
filter 1
yield 2
filter 2
map 2
yield 3
filter 3
yield 4
filter 4
map 4
yield 5
filter 5
yield 6
filter 6
map 6
string(21) "[0,1,2] => [20,40,60]"
string(22) "[0,1,2,3] => [1,2,3,4]"
string(14) "[0,1] => [4,6]"
string(22) "[0,1,2,3] => [1,2,3,4]"
string(14) "[0,1] => [8,9]"
string(14) "[0,1] => [1,2]"
string(14) "[0,1] => [1,2]"
yield 1
0 => 2
yield 2
1 => 4
yield 3
2 => 6
10: 10,20,30
20: 10,20,30
30: 10,20,30
yield 1
0 => 1
yield 2
1 => 2
yield 3
2 => 3
string(14) "[0,1] => [1,2]"
string(16) "InternalIterator"
bool(true)
string(16) "[0,1] => [20,40]"
string(8) "[] => []"
ValueError: Sharp\Internal\Sequence::take(): Argument #1 ($count) must be greater than or equal to 0 in sequence.php on line 149
LogicException: filter 1 in sequence.php on line 152
LogicException: map 1 in sequence.php on line 155
yield 1
yield 2
string(14) "[0,1] => [1,2]"
Exception: Cannot traverse an already closed generator in sequence.php on line 160
Error: Call to private Sharp\Internal\Sequence::__construct() from global scope in sequence.php on line 162
ReflectionException: Class Sharp\Internal\Sequence is an internal class marked as final that cannot be instantiated without invoking its constructor in sequence.php on line 163
Error: Trying to clone an uncloneable object of class Sharp\Internal\Sequence in sequence.php on line 164
Exception: Serialization of 'Sharp\Internal\Sequence' is not allowed in sequence.php on line 165
Exception: Unserialization of 'Sharp\Internal\Sequence' is not allowed in sequence.php on line 166
Error: Cannot create dynamic property Sharp\Internal\Sequence::$extra in sequence.php on line 168
TypeError: Sharp\Internal\Sequence::filter(): Argument #1 ($predicate) must be of type Closure, string given in sequence.php on line 170
bool(true)
NULL
bool(true)
NULL
