--TEST--
list.parallel().map and filter give the lists the list's own map and filter give
--FILE--
<?php
require __DIR__ . '/../vendor/autoload.php';

$widths = range(1, 5000);
var_dump(ParallelList\Widths::doubled($widths) === array_map(static fn (int $width): int => $width * 2, $widths));
var_dump(ParallelList\Widths::wide($widths) === range(101, 5000));
?>
--EXPECT--
bool(true)
bool(true)
