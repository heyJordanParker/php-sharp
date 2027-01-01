--TEST--
An exception gives its memory back
--FILE--
<?php
function turns($count) {
    for ($turn = 0; $turn < $count; $turn++) {
        $e = new Exception("why");
    }
    unset($e);
    gc_collect_cycles();
    return memory_get_usage();
}
turns(1000);
$before = turns(10000);
var_dump(turns(10000) - $before < 20000);
?>
--EXPECT--
bool(true)
