--TEST--
A PHP# List index is a place: a change through it changes the element the list stores
--FILE--
<?php

function attempt(callable $call): void
{
    try {
        var_dump($call());
    } catch (Throwable $e) {
        echo get_class($e), ': ', $e->getMessage(), ' in ', basename($e->getFile()), ' on line ', $e->getLine(), "\n";
    }
}
require __DIR__ . '/vendor/autoload.php'; require_once __DIR__ . '/harness/Reach.php';

for ($round = 0; $round < 100; $round++) {
    ob_start();
    // A List index is a place: add, insert, remove, set and clear change the list stored there.
    attempt(fn () => Demo\Grid::changed([[1, 2], [3]]));
    attempt(fn () => Demo\Grid::cleared([[1, 2], [3]], 0));
    // A change separates the list from a copy that shares it, and an argument reads the list before the change.
    attempt(fn () => Demo\Grid::kept([[1, 2], [3]]));
    attempt(fn () => Demo\Grid::deep([[[1]], [[2]]]));
    attempt(fn () => Demo\Grid::sets([[1 => 1], [2 => 2]]));
    attempt(fn () => Demo\Grid::maps([['a' => 1], ['b' => 2]], 'd', 'b', 'c', 'a'));
    // Through a property, and through a property's set hook, which runs once for each change.
    $grid = new Demo\Grid();
    attempt(fn () => $grid->held());
    attempt(fn () => [$grid->hooked('a', 'b'), $grid->writes]);
    // A write into a Map a property holds goes through the property, and its set hook, as a change does.
    $grid = new Demo\Grid();
    attempt(fn () => [$grid->totalled('d', 'a', 'c'), $grid->writes]);
    // A clear writes the element back through the property's set hook.
    $grid = new Demo\Grid();
    attempt(fn () => [$grid->emptied(), $grid->writes]);
    // After ?., a change reaches the element the list stores, and a null element skips the call, on a
    // local, a property and a property's set hook, whichever path the method takes.
    attempt(fn () => \Demo\Reach::stat(\Demo\Grid::class, 'skipped', [[1], null]));
    $grid = new Demo\Grid();
    attempt(fn () => \Demo\Reach::call($grid, 'spareSkipped'));
    attempt(fn () => [\Demo\Reach::call($grid, 'linesSkipped'), $grid->writes]);
    attempt(fn () => \Demo\Reach::stat(\Demo\Grid::class, 'otherSkips', [null], [null], [null], 'a'));
    // The index before ?. is a bare read, so a missing index throws, whatever the method, and on a
    // property and a property's set hook, which never runs.
    attempt(fn () => Demo\Grid::pastAdd([[1]]));
    attempt(fn () => Demo\Grid::pastClear([[1]]));
    attempt(fn () => Demo\Grid::pastRemove([[1]]));
    attempt(fn () => Demo\Grid::pastCount([[1]]));
    attempt(fn () => Demo\Grid::pastContains([[1]]));
    attempt(fn () => \Demo\Reach::stat(\Demo\Grid::class, 'pastEntries', [[1]]));
    $grid = new Demo\Grid();
    attempt(fn () => $grid->spareMissing());
    attempt(function () use ($grid) { $grid->linesMissing(); });
    attempt(fn () => $grid->writes);
    // is, as and match read a List index bare too: a null element fails the test, and a missing index throws.
    attempt(fn () => [Demo\Grid::tested([3, null], 0), Demo\Grid::tested([3, null], 1)]);
    attempt(fn () => Demo\Grid::tested([3], 9));
    attempt(fn () => [Demo\Grid::cast([3, null], 0), Demo\Grid::cast([3, null], 1)]);
    attempt(fn () => Demo\Grid::cast([3], 9));
    attempt(fn () => [Demo\Grid::matched([3, null], 0), Demo\Grid::matched([3, null], 1)]);
    attempt(fn () => Demo\Grid::matched([3], 9));
    // An index write replaces the element, and throws past either end, where PHP would append or leave a gap.
    attempt(fn () => Demo\Grid::replaced([1, 2], 1, 5));
    attempt(fn () => Demo\Grid::replaced([1, 2], 2, 5));
    attempt(fn () => Demo\Grid::replaced([1, 2], -1, 5));
    // op=, ++ and -- write what the operator gives; x[i]++ gives the element before, and x[i] = v gives v.
    attempt(fn () => Demo\Grid::stepped([1, 2, 7]));
    attempt(fn () => \Demo\Reach::stat(\Demo\Grid::class, 'joined', ['a'], [1.25]));
    attempt(fn () => Demo\Grid::stepPast([1]));
    // Through a property, and through a property's set hook, which runs once for each write.
    $grid = new Demo\Grid();
    attempt(fn () => $grid->rowsReplaced());
    attempt(fn () => [$grid->tableReplaced(), $grid->writes]);
    // An index that runs something runs once.
    attempt(fn () => (new Demo\Grid())->stepOnce([[1, 2], [3, 4]]));
    // An element a plain PHP ArrayAccess object gives is a collection of its own.
    attempt(fn () => Demo\Grid::doubled(new Illuminate\Support\Collection([[1, 2]])));
    // An index that runs something runs once.
    attempt(fn () => (new Demo\Grid())->once([[1, 2], [3]]));
    // A missing index throws as a bare read does, and leaves no gap in the list.
    attempt(fn () => Demo\Grid::missing([[1]], 5));
    attempt(fn () => Demo\Grid::cleared([[1]], 1));
    attempt(fn () => Demo\Grid::missingWrite([['a' => 1]], 2, 'c'));
    attempt(fn () => (new Demo\Grid())->rowsMissing(9));
    $grid = new Demo\Grid();
    attempt(fn () => [$grid->tableMissing(9), $grid->writes]);
    // An element that is an object is the object, so a change to it sticks, and a missing index throws.
    attempt(fn () => Demo\Point::moved([new Demo\Point()], 0)[0]->x);
    attempt(fn () => Demo\Point::moved([new Demo\Point()], 5));
    // A property read after ?. gives null for a null element, on a local, a property and a hooked
    // property, and a missing index throws.
    attempt(fn () => (new Demo\Point())->read([new Demo\Point(), null]));
    attempt(fn () => Demo\Point::readPast([new Demo\Point()]));
    attempt(fn () => (new Demo\Point())->farPast([new Demo\Point()]));
    $output = ob_get_clean();
}

echo $output;
--EXPECT--
array(2) {
  [0]=>
  array(2) {
    [0]=>
    int(2)
    [1]=>
    int(5)
  }
  [1]=>
  array(2) {
    [0]=>
    int(8)
    [1]=>
    int(3)
  }
}
array(2) {
  [0]=>
  array(0) {
  }
  [1]=>
  array(1) {
    [0]=>
    int(3)
  }
}
array(2) {
  [0]=>
  array(2) {
    [0]=>
    int(1)
    [1]=>
    int(2)
  }
  [1]=>
  array(3) {
    [0]=>
    int(1)
    [1]=>
    int(2)
    [2]=>
    int(2)
  }
}
array(2) {
  [0]=>
  array(1) {
    [0]=>
    array(1) {
      [0]=>
      int(1)
    }
  }
  [1]=>
  array(1) {
    [0]=>
    array(2) {
      [0]=>
      int(2)
      [1]=>
      int(3)
    }
  }
}
array(2) {
  [0]=>
  array(2) {
    [0]=>
    int(1)
    [1]=>
    int(4)
  }
  [1]=>
  array(0) {
  }
}
array(2) {
  [0]=>
  array(1) {
    ["d"]=>
    int(4)
  }
  [1]=>
  array(2) {
    ["b"]=>
    int(2)
    ["c"]=>
    int(3)
  }
}
array(2) {
  [0]=>
  array(3) {
    [0]=>
    int(1)
    [1]=>
    int(2)
    [2]=>
    int(9)
  }
  [1]=>
  array(0) {
  }
}
array(2) {
  [0]=>
  array(1) {
    [0]=>
    array(1) {
      ["b"]=>
      int(2)
    }
  }
  [1]=>
  int(2)
}
array(2) {
  [0]=>
  array(3) {
    ["a"]=>
    int(1)
    ["c"]=>
    int(3)
    ["d"]=>
    int(4)
  }
  [1]=>
  int(2)
}
array(2) {
  [0]=>
  array(2) {
    [0]=>
    array(0) {
    }
    [1]=>
    array(1) {
      [0]=>
      int(3)
    }
  }
  [1]=>
  int(1)
}
array(4) {
  [0]=>
  array(2) {
    [0]=>
    array(2) {
      [0]=>
      int(1)
      [1]=>
      int(5)
    }
    [1]=>
    NULL
  }
  [1]=>
  NULL
  [2]=>
  NULL
  [3]=>
  NULL
}
array(4) {
  [0]=>
  array(2) {
    [0]=>
    array(2) {
      [0]=>
      int(1)
      [1]=>
      int(5)
    }
    [1]=>
    NULL
  }
  [1]=>
  NULL
  [2]=>
  NULL
  [3]=>
  NULL
}
array(2) {
  [0]=>
  array(4) {
    [0]=>
    array(2) {
      [0]=>
      array(2) {
        [0]=>
        int(1)
        [1]=>
        int(5)
      }
      [1]=>
      NULL
    }
    [1]=>
    NULL
    [2]=>
    NULL
    [3]=>
    NULL
  }
  [1]=>
  int(1)
}
array(10) {
  [0]=>
  array(1) {
    [0]=>
    NULL
  }
  [1]=>
  NULL
  [2]=>
  NULL
  [3]=>
  NULL
  [4]=>
  array(1) {
    [0]=>
    NULL
  }
  [5]=>
  NULL
  [6]=>
  NULL
  [7]=>
  array(1) {
    [0]=>
    NULL
  }
  [8]=>
  NULL
  [9]=>
  NULL
}
Sharp\ArgumentOutOfRangeException: Undefined array key 9 in Grid.sharp on line 201
Sharp\ArgumentOutOfRangeException: Undefined array key 9 in Grid.sharp on line 208
Sharp\ArgumentOutOfRangeException: Undefined array key 9 in Grid.sharp on line 215
Sharp\ArgumentOutOfRangeException: Undefined array key 9 in Grid.sharp on line 219
Sharp\ArgumentOutOfRangeException: Undefined array key 9 in Grid.sharp on line 221
Sharp\ArgumentOutOfRangeException: Undefined array key 9 in Grid.sharp on line 223
Sharp\ArgumentOutOfRangeException: Undefined array key 9 in Grid.sharp on line 225
Sharp\ArgumentOutOfRangeException: Undefined array key 9 in Grid.sharp on line 238
int(0)
array(2) {
  [0]=>
  bool(true)
  [1]=>
  bool(false)
}
Sharp\ArgumentOutOfRangeException: Undefined array key 9 in Grid.sharp on line 227
array(2) {
  [0]=>
  int(3)
  [1]=>
  NULL
}
Sharp\ArgumentOutOfRangeException: Undefined array key 9 in Grid.sharp on line 229
array(2) {
  [0]=>
  string(6) "size 3"
  [1]=>
  string(4) "none"
}
Sharp\ArgumentOutOfRangeException: Undefined array key 9 in Grid.sharp on line 231
array(2) {
  [0]=>
  int(1)
  [1]=>
  int(5)
}
Sharp\ArgumentOutOfRangeException: Undefined array key 2 in Grid.sharp on line 258
Sharp\ArgumentOutOfRangeException: Undefined array key -1 in Grid.sharp on line 258
array(6) {
  [0]=>
  int(12)
  [1]=>
  int(2)
  [2]=>
  int(40)
  [3]=>
  int(13)
  [4]=>
  int(1)
  [5]=>
  int(40)
}
array(3) {
  [0]=>
  array(1) {
    [0]=>
    string(2) "a!"
  }
  [1]=>
  array(1) {
    [0]=>
    float(2.75)
  }
  [2]=>
  float(1.75)
}
Sharp\ArgumentOutOfRangeException: Undefined array key 5 in Grid.sharp on line 290
array(2) {
  [0]=>
  array(2) {
    [0]=>
    int(1)
    [1]=>
    int(9)
  }
  [1]=>
  array(2) {
    [0]=>
    int(5)
    [1]=>
    int(5)
  }
}
array(2) {
  [0]=>
  array(2) {
    [0]=>
    array(2) {
      [0]=>
      int(6)
      [1]=>
      int(2)
    }
    [1]=>
    array(1) {
      [0]=>
      int(7)
    }
  }
  [1]=>
  int(2)
}
array(2) {
  [0]=>
  array(2) {
    [0]=>
    int(1)
    [1]=>
    int(12)
  }
  [1]=>
  array(2) {
    [0]=>
    int(3)
    [1]=>
    int(4)
  }
}
array(2) {
  [0]=>
  int(2)
  [1]=>
  int(4)
}
array(2) {
  [0]=>
  array(1) {
    [0]=>
    int(1)
  }
  [1]=>
  array(1) {
    [0]=>
    int(3)
  }
}
Sharp\ArgumentOutOfRangeException: Undefined array key 5 in Grid.sharp on line 130
Sharp\ArgumentOutOfRangeException: Undefined array key 1 in Grid.sharp on line 56
Sharp\ArgumentOutOfRangeException: Undefined array key 2 in Grid.sharp on line 137
Sharp\ArgumentOutOfRangeException: Undefined array key 9 in Grid.sharp on line 243
Sharp\ArgumentOutOfRangeException: Undefined array key 9 in Grid.sharp on line 249
int(8)
Sharp\ArgumentOutOfRangeException: Undefined array key 5 in Point.sharp on line 39
array(7) {
  [0]=>
  int(0)
  [1]=>
  NULL
  [2]=>
  NULL
  [3]=>
  int(0)
  [4]=>
  NULL
  [5]=>
  int(0)
  [6]=>
  NULL
}
Sharp\ArgumentOutOfRangeException: Undefined array key 5 in Point.sharp on line 27
Sharp\ArgumentOutOfRangeException: Undefined array key 5 in Point.sharp on line 32
