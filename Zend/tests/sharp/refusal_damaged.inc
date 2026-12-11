<?php

// Each damage refusal_damaged.phpt gives Shop.sharp's compiled file, and the refusal each one gets from an engine that
// runs with $refusal_settings.
require __DIR__ . '/project.inc';

$refusal_settings ??= [];

$root = compile_project('damaged', ['Shop.sharp' => SHOP, 'Counter.sharp' => COUNTER]);
$compiled = 'Shop.sharpc';
$bytes = zend_test_sharp_generation_read($root, $compiled);
$listed = zend_test_sharp_generation_read($root, 'generation.inputs');
$header = unit_layout('sharp_unit_header');
['nodes' => $nodes, 'children' => $children, 'root' => $top, 'inputs' => $inputs] = unpack('Vnodes/Vchildren/Vroot/x4/Vinputs', $bytes, $header['node_count']);
$first_node = $header['size'] + 16 * $inputs;
$first_child = $first_node + 56 * $nodes;
$texts = $first_child + 4 * $children;
// The fields of node $index the cases change: its kind, its children, its value's tag and its text.
$node = fn (int $index) => unpack('vkind/x14/Vfirst_child/Vchild_count/Cvalue/x23/Voffset/Vlen', $bytes, $first_node + 56 * $index);
$first = fn (callable $holds) => array_find(range(0, $nodes - 1), fn (int $index) => $holds($node($index)));
$demo = $first(fn (array $node) => $node['kind'] === 64 && $node['value'] === 5 && substr($bytes, $texts + $node['offset'], $node['len']) === 'Demo');
$value = $first(fn (array $node) => $node['kind'] === 64);
$return = $first(fn (array $node) => $node['kind'] === 278);
echo $children >= 7 ? '' : "the file holds too few children for the kind case\n";
echo $node($top)['child_count'] >= 2 ? '' : "the file's statement list holds too few statements for the shared case\n";

function refused(string $damage, callable $write): void
{
    global $root, $compiled, $bytes, $listed, $refusal_settings;
    zend_test_sharp_generation_write($root, $compiled, $bytes);
    zend_test_sharp_generation_write($root, 'generation.inputs', $listed);
    $write();
    echo $damage, ': ';
    refusal("$root/Shop.sharp", $refusal_settings);
}

foreach ([
    'one byte too long' => fn () => zend_test_sharp_generation_write($root, $compiled, $bytes . "\0"),
    'one byte too short' => fn () => zend_test_sharp_generation_write($root, $compiled, substr($bytes, 0, -1)),
    'shorter than a header' => fn () => zend_test_sharp_generation_write($root, $compiled, substr($bytes, 0, $header['size'] - 1)),
    'a root past the nodes' => fn () => overwrite($root, $compiled, $header['root'], pack('V', $nodes)),
    'a library version past the texts' => fn () => overwrite($root, 'generation.inputs', unit_layout('sharp_generation_header')['library_version'], pack('V', 0x7fffffff)),
    // The namespace's name "Demo" becomes the int 0x4141414141414141, which zend_compile would read as a string.
    'sections changed after mago wrote them' => function () use ($root, $compiled, $first_node, $demo) {
        overwrite($root, $compiled, $first_node + 56 * $demo + 24, chr(3));
        overwrite($root, $compiled, $first_node + 56 * $demo + 32, pack('P', 0x4141414141414141));
    },
] as $damage => $write) {
    refused($damage, $write);
}

// Each tree below gets the hash of its sections again, so the engine reads the tree the case changed.
foreach ([
    'a child past the nodes' => fn () => overwrite($root, $compiled, $first_child, pack('V', $nodes)),
    'a text past the texts' => fn () => overwrite($root, $compiled, $first_node + 48, pack('V', 0x7fffffff)),
    // php-src's kinds take at most 6 children, and 0x0701 would take 7.
    'a kind php-src does not declare' => function () use ($root, $compiled, $first_node, $top) {
        overwrite($root, $compiled, $first_node + 56 * $top, pack('v', 0x0701));
        overwrite($root, $compiled, $first_node + 56 * $top + 16, pack('VV', 0, 7));
    },
    'a return with two children' => fn () => overwrite($root, $compiled, $first_node + 56 * $return + 20, pack('V', 2)),
    'a statement list that holds itself' => fn () => overwrite($root, $compiled, $first_child + 4 * $node($top)['first_child'], pack('V', $top)),
    // The statement list's second statement becomes its first one again, which the tree then reaches twice.
    'a statement two places hold' => fn () => overwrite(
        $root,
        $compiled,
        $first_child + 4 * ($node($top)['first_child'] + 1),
        substr($bytes, $first_child + 4 * $node($top)['first_child'], 4),
    ),
    'a value tag past SHARP_STRING' => fn () => overwrite($root, $compiled, $first_node + 56 * $value + 24, chr(9)),
] as $damage => $write) {
    refused($damage, function () use ($write, $root, $compiled) {
        $write();
        rehash_sections($root, $compiled);
    });
}

refused('the file as mago wrote it', fn () => null);
remove_project($root);
