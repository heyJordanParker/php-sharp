--TEST--
A PHP# struct keys a Map and joins a Set by its whole value, and reads back as the struct it was
--FILE--
<?php

namespace {
    use Demo\Spot;
    use Demo\StructKeys;

    function attempt(callable $call): void
    {
        try {
            var_dump($call());
        } catch (Throwable $e) {
            echo get_class($e), ': ', $e->getMessage(), ' in ', basename($e->getFile()), ' on line ', $e->getLine(), "\n";
        }
    }
    require __DIR__ . '/harness/Standing.inc';
    require __DIR__ . '/vendor/autoload.php';

    // Each round runs every method, so the JIT variants compile them before the last round, whose output is printed.
    for ($round = 0; $round < 100; $round++) {
        ob_start();
        // Two equal structs are one key, in an index write, a literal and a Set, and a loop reads each key back.
        $counts = StructKeys::counts();
        attempt(fn () => $counts);
        attempt(fn () => StructKeys::read($counts));
        attempt(fn () => StructKeys::literal());
        attempt(fn () => StructKeys::spots());
        // -0.0 and 0.0 are one key, and so are two Maps that == calls equal, in any order.
        $routes = StructKeys::routes(
            StructKeys::route(0.0, ['b' => 2, 'a' => 1, '7' => 3]),
            StructKeys::route(-0.0, ['a' => 1, '7' => 3, 'b' => 2]),
        );
        attempt(fn () => [count($routes), $routes->values()]);
        // A key reads back as the struct it was, nested struct, enums, float, Map and string included.
        attempt(fn () => StructKeys::keys($routes));
        $output = ob_get_clean();
    }

    echo $output;

    // Plain PHP's struct joins a Set by its value too, and a struct holding an object joins by that object.
    attempt(fn () => new Sharp\Set([new Spot(1, 2), new Spot(1, 2)]));
    $held = new stdClass();
    attempt(fn () => count(new Sharp\Set([new Demo\Boxed([$held]), new Demo\Boxed([$held]), new Demo\Boxed([new stdClass()])])));
}
--EXPECTF--
object(Sharp\Map)#%d (2) {
  [0]=>
  array(2) {
    [0]=>
    object(Demo\Spot)#%d (2) {
      ["x"]=>
      int(1)
      ["y"]=>
      int(2)
    }
    [1]=>
    int(2)
  }
  [1]=>
  array(2) {
    [0]=>
    object(Demo\Spot)#%d (2) {
      ["x"]=>
      int(2)
      ["y"]=>
      int(1)
    }
    [1]=>
    int(3)
  }
}
array(2) {
  [0]=>
  int(212)
  [1]=>
  int(321)
}
object(Sharp\Map)#%d (1) {
  [0]=>
  array(2) {
    [0]=>
    object(Demo\Spot)#%d (2) {
      ["x"]=>
      int(1)
      ["y"]=>
      int(2)
    }
    [1]=>
    int(2)
  }
}
array(2) {
  [0]=>
  object(Demo\Spot)#%d (2) {
    ["x"]=>
    int(1)
    ["y"]=>
    int(2)
  }
  [1]=>
  object(Demo\Spot)#%d (2) {
    ["x"]=>
    int(3)
    ["y"]=>
    int(4)
  }
}
array(2) {
  [0]=>
  int(1)
  [1]=>
  array(1) {
    [0]=>
    int(2)
  }
}
array(1) {
  [0]=>
  object(Demo\Route)#%d (7) {
    ["stops"]=>
    array(1) {
      [0]=>
      object(Demo\Spot)#%d (2) {
        ["x"]=>
        int(1)
        ["y"]=>
        int(2)
      }
    }
    ["standing"]=>
    enum(Lib\Standing::Active)
    ["tone"]=>
    enum(Demo\Tone::Warm)
    ["length"]=>
    float(0)
    ["tolls"]=>
    object(Sharp\Map)#%d (3) {
      [0]=>
      array(2) {
        [0]=>
        string(1) "b"
        [1]=>
        int(2)
      }
      [1]=>
      array(2) {
        [0]=>
        string(1) "a"
        [1]=>
        int(1)
      }
      [2]=>
      array(2) {
        [0]=>
        string(1) "7"
        [1]=>
        int(3)
      }
    }
    ["note"]=>
    string(11) "a "quoted"
"
    ["open"]=>
    bool(true)
  }
}
object(Sharp\Set)#%d (1) {
  [0]=>
  object(Demo\Spot)#%d (2) {
    ["x"]=>
    int(1)
    ["y"]=>
    int(2)
  }
}
int(2)
