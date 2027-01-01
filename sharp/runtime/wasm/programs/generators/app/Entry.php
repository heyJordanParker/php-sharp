<?php

// Each way a generator of plain PHP goes on, and the classes and functions of PHP's that a program names in a text.
final class Entry
{
    private function count(int $to)
    {
        try {
            for ($i = 1; $i <= $to; $i++) {
                $sent = yield $i;
                if ($sent !== null) {
                    echo "sent ", $sent, "\n";
                }
            }

            return 'done ' . $to;
        } finally {
            echo "closed ", $to, "\n";
        }
    }

    private static function keyed(string $name)
    {
        yield 'a' => $name;
        yield from ['x' => 1, 'y' => 2];
        $got = yield from (new self())->count(2);
        echo $got, "\n";
        yield from new ArrayIterator(['walked' => 1.5]);
        yield 5 => strlen($name);
        yield 'last';
    }

    private static function catches()
    {
        while (true) {
            try {
                $x = yield 'ready';
                echo "got $x\n";
            } catch (RuntimeException $e) {
                echo 'caught ', $e->getMessage(), "\n";
                yield 'after';
            }
        }
    }

    private static function outer()
    {
        try {
            yield from self::catches();
        } finally {
            echo "outer closed\n";
        }
    }

    private static function fails()
    {
        yield 1;
        throw new LogicException('inside');
    }

    private static function pair($a, $b): string
    {
        return "$a-$b";
    }

    private static function nested()
    {
        $r = self::pair(str_repeat('p', 3), yield 'first');
        $r .= self::pair(yield 'second', yield 'third');

        return $r;
    }

    private static function told(string $of, callable $does): void
    {
        try {
            $does();
            echo $of, " ran\n";
        } catch (Throwable $e) {
            echo $of, ': ', get_class($e), ' ', $e->getMessage(), "\n";
        }
    }

    public static function run(): void
    {
        foreach ((new self())->count(3) as $key => $value) {
            echo $key, '=>', $value, "\n";
        }
        foreach ((new self())->count(9) as $value) {
            if ($value === 2) {
                break;
            }
        }
        foreach (self::keyed('héllo') as $key => $value) {
            echo $key, '=>', $value, "\n";
        }
        $g = self::catches();
        echo $g->current(), "\n";
        echo $g->send('one'), "\n";
        echo $g->throw(new RuntimeException('two')), "\n";
        $g->next();
        echo $g->current(), "\n";
        $o = self::outer();
        echo $o->current(), "\n";
        echo $o->send('through'), "\n";
        echo $o->throw(new RuntimeException('down')), "\n";
        unset($o);
        $f = self::fails();
        self::told('a throw inside', function () use ($f) {
            foreach ($f as $v) {
                echo $v, "\n";
            }
        });
        var_dump($f->valid());
        self::told('getReturn', fn () => $f->getReturn());
        self::told('a second walk', function () use ($f) {
            foreach ($f as $v) {
                echo $v;
            }
        });
        $late = (new self())->count(4);
        $late->next();
        self::told('a late rewind', fn () => $late->rewind());
        unset($late);
        self::told('a throw before the start', fn () => self::fails()->throw(new DomainException('early')));
        self::told('a throw of no exception', fn () => self::fails()->throw(5));
        $n = self::nested();
        $n->current();
        $n->send('1');
        $n->send('2');
        $n->send('3');
        echo $n->getReturn(), "\n";
        $list = [5, 6];
        $closure = function () use ($list) {
            foreach ($list as $one) {
                yield $one * 2;
            }
        };
        echo implode(',', iterator_to_array($closure())), "\n";
        echo get_class($closure()), ' ', $closure() instanceof Traversable ? 'walks' : 'not', "\n";
        $left = (new self())->count(7);
        $left->current();
        unset($left);
        $never = (new self())->count(8);
        unset($never);
        $many = 0;
        for ($i = 0; $i < 20000; $i++) {
            foreach ((function () use ($i) { yield str_repeat('x', $i % 50); yield $i; })() as $one) {
                $many += is_int($one) ? 1 : strlen($one);
            }
        }
        echo $many, "\n";

        $object = new ArrayObject(['k' => 'v']);
        echo count($object), ' ', $object['k'], ' ', get_class($object->getIterator()), "\n";
        $up = 'strtoupper';
        echo $up('abc'), ' ', implode(',', array_map('ucfirst', ['ab', 'cd'])), "\n";
        echo function_exists('strrev') ? 'there' : 'missing', ' ', call_user_func('strrev', 'abc'), "\n";
        $day = new DateTimeImmutable('2024-02-29 12:00:00 UTC');
        echo $day->format('Y-m-d'), ' ', $day instanceof DateTimeInterface ? 'date' : 'not', "\n";
        $queue = new SplPriorityQueue();
        $queue->insert('low', 1);
        $queue->insert('high', 9);
        echo $queue->extract(), ' ', (new ReflectionClass(self::class))->getShortName(), "\n";
    }
}
