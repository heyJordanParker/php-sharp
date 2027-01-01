--TEST--
The collector frees an ArrayObject that holds itself
--FILE--
<?php
function turns($count) {
    for ($turn = 0; $turn < $count; $turn++) {
        $o = new ArrayObject([1]);
        $o[0] = $o;
    }
    unset($o);
    gc_collect_cycles();
    return memory_get_usage();
}
turns(1000);
$before = turns(10000);
var_dump(turns(10000) - $before < 20000);
?>
--EXPECT--
bool(true)
