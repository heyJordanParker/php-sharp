--TEST--
A PHP# struct is a value: a changed copy leaves the original, == compares by value, a generic one carries its type arguments, and plain PHP can't change or inherit it
--FILE--
<?php

namespace {
    use Demo\Stamp;
    use Demo\Structs;

    function attempt(callable $call): void
    {
        try {
            var_dump($call());
        } catch (Throwable $e) {
            echo get_class($e), ': ', $e->getMessage(), ' in ', basename($e->getFile()), ' on line ', $e->getLine(), "\n";
        }
    }
    require __DIR__ . '/harness/Probe.php'; require_once __DIR__ . '/harness/Reach.php';
    require __DIR__ . '/vendor/autoload.php';

    // Each round runs every method, so the JIT variants compile them before the last round, whose output is printed.
    for ($round = 0; $round < 100; $round++) {
        ob_start();
        // A changed copy leaves the original, and with runs the init body of the property it sets.
        $stamp = Structs::stamp('post', 1);
        $heavier = $stamp->heavier();
        $renamed = Structs::renamed($stamp, '  first  ');
        attempt(fn () => [$stamp->weight, $heavier->weight, $stamp->shown, $renamed->shown, $renamed->weight]);
        // An object initializer from another class runs the init body too.
        attempt(fn () => Structs::shown('post', '  card  ')->shown);
        // == compares by value, and a struct equals no null and no value of another type.
        attempt(fn () => [
            Structs::same($stamp, Structs::stamp('post', 1)),
            Structs::same($stamp, $heavier),
            Structs::sameOrNull($stamp, null),
            \Demo\Reach::stat(\Demo\Structs::class, 'sameAsAny', $stamp, 'post'),
            \Demo\Reach::stat(\Demo\Structs::class, 'sameAsAny', $stamp, Structs::stamp('post', 1)),
        ]);
        // contains finds an equal struct, and two Lists and two Maps of equal structs are equal, a Map in any order.
        attempt(fn () => [
            Structs::holds([$heavier, Structs::stamp('post', 1)], $stamp),
            Structs::holds([$heavier], $stamp),
            Structs::sameLists([$stamp, $heavier], [Structs::stamp('post', 1), $stamp->heavier()]),
            Structs::sameLists([$stamp, $heavier], [$heavier, $stamp]),
            Structs::sameMaps(['a' => $stamp, 'b' => $heavier], ['b' => $stamp->heavier(), 'a' => Structs::stamp('post', 1)]),
            Structs::sameMaps(['a' => $stamp], ['a' => $heavier]),
        ]);
        // A generic struct carries its type arguments through a swap, a changed copy, ==, parse and its ok(), a type
        // test, a Map key, and each type argument's own statics.
        $pair = Structs::pair(1, 'a');
        attempt(fn () => [Structs::swapped($pair)->first, Structs::renumbered($pair, 2)->first, $pair->first]);
        attempt(fn () => [Structs::samePairs($pair, Structs::pair(1, 'a')), Structs::samePairs($pair, Structs::pair(2, 'a'))]);
        attempt(fn () => [
            \Demo\Reach::stat(\Demo\Structs::class, 'isPair', $pair),
            \Demo\Reach::stat(\Demo\Structs::class, 'isPair', Structs::swapped($pair)),
            \Demo\Reach::stat(\Demo\Structs::class, 'isPair', Structs::renumbered($pair, 2)),
            \Demo\Reach::stat(\Demo\Structs::class, 'isPair', \Demo\Reach::stat(\Demo\Structs::class, 'parsed', ['first' => 3, 'second' => 'c'])),
        ]);
        attempt(fn () => \Demo\Reach::stat(\Demo\Structs::class, 'parsed', ['first' => 'x', 'second' => 4])->first);
        attempt(fn () => \Demo\Reach::stat(\Demo\Structs::class, 'tried', ['first' => 'x', 'second' => 'c']));
        attempt(fn () => Structs::keys($pair, Structs::pair(1, 'a')));
        attempt(fn () => Structs::made());
        // A field of a generic struct is read with the field's type arguments.
        attempt(fn () => \Demo\Reach::stat(\Demo\Structs::class, 'isPair', \Demo\Reach::stat(\Demo\Structs::class, 'wrapped', ['inner' => ['first' => 5, 'second' => 'e']])->inner));
        attempt(fn () => \Demo\Reach::stat(\Demo\Structs::class, 'wrapped', ['inner' => ['first' => 'x', 'second' => 'e']]));
        $output = ob_get_clean();
    }

    echo $output;

    // Plain PHP can't change a struct: a write and clone with values throw.
    attempt(function () use ($stamp) { $stamp->name = 'x'; });
    attempt(function () use ($stamp) { $stamp->shown = 'x'; });
    attempt(fn () => clone($stamp, ['name' => 'x']));
    // Nor inherit one: a struct is a final class.
    eval('class Sticker extends Demo\Stamp {}');
}
--EXPECTF--
array(5) {
  [0]=>
  int(1)
  [1]=>
  int(2)
  [2]=>
  string(0) ""
  [3]=>
  string(5) "first"
  [4]=>
  int(1)
}
string(4) "card"
array(5) {
  [0]=>
  bool(true)
  [1]=>
  bool(false)
  [2]=>
  bool(false)
  [3]=>
  bool(false)
  [4]=>
  bool(true)
}
array(6) {
  [0]=>
  bool(true)
  [1]=>
  bool(false)
  [2]=>
  bool(true)
  [3]=>
  bool(false)
  [4]=>
  bool(true)
  [5]=>
  bool(false)
}
array(3) {
  [0]=>
  string(1) "a"
  [1]=>
  int(2)
  [2]=>
  int(1)
}
array(2) {
  [0]=>
  bool(true)
  [1]=>
  bool(false)
}
array(4) {
  [0]=>
  bool(true)
  [1]=>
  bool(false)
  [2]=>
  bool(true)
  [3]=>
  bool(true)
}
Sharp\InvalidOperationException: first: expected int, got string 'x'; second: expected string, got int 4 in Result.sharp on line 15
NULL
int(1)
string(23) "int string | string int"
bool(true)
Sharp\InvalidOperationException: inner.first: expected int, got string 'x' in Result.sharp on line 15
Error: Cannot modify readonly property Demo\Stamp::$name in struct_values.php on line 69
Error: Cannot modify protected(set) property Demo\Stamp::$shown from global scope in struct_values.php on line 70
Error: Cannot modify protected(set) readonly property Demo\Stamp::$name from global scope in struct_values.php on line 71

Fatal error: Class Sticker cannot extend final class Demo\Stamp in %sstruct_values.php(%d) : eval()'d code on line %d
