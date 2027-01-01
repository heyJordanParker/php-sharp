--TEST--
The collector frees an SplObjectStorage, an SplQueue, an SplFixedArray and a heap that hold themselves
--FILE--
<?php
function grows($make) {
    $turns = function ($count) use ($make) {
        for ($turn = 0; $turn < $count; $turn++) {
            $make();
        }
        gc_collect_cycles();
        return memory_get_usage();
    };
    $turns(1000);
    $before = $turns(5000);
    return $turns(5000) - $before > 20000;
}
var_dump(
    grows(function () { $o = new SplObjectStorage; $o[$o] = 1; }),
    grows(function () { $o = new SplQueue; $o[] = $o; }),
    grows(function () { $o = new SplFixedArray(1); $o[0] = $o; }),
    grows(function () { $o = new SplPriorityQueue; $o->insert($o, 1); }),
);
?>
--EXPECT--
bool(false)
bool(false)
bool(false)
bool(false)
