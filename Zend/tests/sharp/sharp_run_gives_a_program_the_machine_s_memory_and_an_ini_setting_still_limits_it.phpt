--TEST--
sharp run gives a program the machine's memory, where PHP's default stops it at 128 MB, and a memory_limit in the project's ini setting still limits it
--FILE--
<?php
require __DIR__ . '/sharp_run.inc';

$script = "<?php\n\$text = str_repeat('x', (int) \$argv[1] * 1024 * 1024);\necho 'length=', strlen(\$text), ' limit=', ini_get('memory_limit'), \"\\n\";\n";
$root = program_project('sharp-run-memory', 'vendor', ['vendor/bin/tool' => $script]);
sharp_install($root);

[$output, $status] = sharp($root, 'run vendor/bin/tool 300');
$line = array_values(array_filter(explode("\n", $output), fn ($line) => str_starts_with($line, 'length=')));
echo $line[0] ?? $output, " (exit $status)\n";

mkdir("$root/ini");
file_put_contents("$root/ini/limit.ini", "memory_limit=64M\n");
putenv("PHP_INI_SCAN_DIR=$root/ini");
[$output, $status] = sharp($root, 'run vendor/bin/tool 100');
echo preg_match('/Allowed memory size of (\d+) bytes exhausted/', $output, $match) ? "memory error at $match[1] bytes" : $output, " (exit $status)\n";

remove_install($root);
remove_project($root);
?>
--EXPECT--
length=314572800 limit=-1 (exit 0)
memory error at 67108864 bytes (exit 255)
