--TEST--
JsonValue hashes a float by the text RFC 8785 writes for it, which has an exponent only below 1e-6 and from 1e21
--FILE--
<?php
require __DIR__ . '/Container.inc';

$root = container_project('json-value-numbers');
foreach ([
    ['0.00001', 0.00001],
    ['0.000001', 0.000001],
    ['1e-7', 0.0000001],
    ['-1.5e-7', -0.00000015],
    ['0.1', 0.1],
    ['-0.000125', -0.000125],
    ['333333333.3333333', 333333333.33333329],
    ['10000000000000000000', 1e19],
    ['100000000000000000000', 1e20],
    ['1e+21', 1e21],
    ['1e+25', 1e25],
    ['1.5e+300', 1.5e300],
    ['-1e+30', -1e30],
] as [$written, $number]) {
    echo $written, ' ', (new Sharp\Encoding\JsonValue($number))->hash() === crc32($written) ? 'ok' : 'differs', "\n";
}
remove_project($root);
?>
--EXPECT--
0.00001 ok
0.000001 ok
1e-7 ok
-1.5e-7 ok
0.1 ok
-0.000125 ok
333333333.3333333 ok
10000000000000000000 ok
100000000000000000000 ok
1e+21 ok
1e+25 ok
1.5e+300 ok
-1e+30 ok
