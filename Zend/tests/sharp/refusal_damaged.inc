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
['code' => $code_size, 'inputs' => $inputs] = unpack('Vcode/Vinputs', $bytes, $header['code_size']);
['nodes' => $nodes, 'children' => $children, 'texts' => $texts] = unpack(
    'Vnodes/Vchildren/Vroot/Vtexts', $bytes, $header['node_count']);
// The code follows the file's tree and its texts. It starts with the hash of the engine's build, then the count of the
// file's `extern` lines, which this file has none of, then the length of the stored script and the stored script, which
// starts with the magic of opcache's file cache.
$code = $header['size'] + 16 * $inputs + 56 * $nodes + 4 * $children + $texts;
$engine = 16;
$script = $code + $engine + 4 + 4;
echo $code_size > $engine + 8 && substr($bytes, $script, 8) === "OPCACHE\0" ? '' : "the file's code is not laid out as the cases expect\n";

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
    'a library version past the texts' => fn () => overwrite($root, 'generation.inputs', unit_layout('sharp_generation_header')['library_version'], pack('V', 0x7fffffff)),
    'the code of another engine build' => fn () => overwrite($root, $compiled, $code, chr(ord($bytes[$code]) ^ 0xff)),
    'a count of `extern` lines past the code' => fn () => overwrite($root, $compiled, $code + $engine, pack('V', 0x7fffffff)),
    'a stored script past the code' => fn () => overwrite($root, $compiled, $code + $engine + 4, pack('V', 0x7fffffff)),
    'a stored script that is none' => fn () => overwrite($root, $compiled, $script, 'X'),
] as $damage => $write) {
    refused($damage, $write);
}

refused('the file as mago wrote it', fn () => null);
remove_project($root);
