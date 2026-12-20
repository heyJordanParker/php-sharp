--TEST--
sharp run <script.php> runs a PHP script of the project on the one host with its argument, exits with its code, and sets no time limit
--FILE--
<?php
require __DIR__ . '/sharp_run.inc';

$script = "<?php\necho 'argument=', \$argv[1], ' limit=', ini_get('max_execution_time'), \"\\n\";\nexit(3);\n";
$root = program_project('sharp-run-script', 'vendor', ['vendor/bin/tool' => $script]);
sharp_install($root);

[$output, $status] = sharp($root, 'run vendor/bin/tool hello');
$line = array_values(array_filter(explode("\n", $output), fn ($line) => str_starts_with($line, 'argument=')));
echo $line[0] ?? $output, " (exit $status)\n";

remove_install($root);
remove_project($root);
?>
--EXPECT--
argument=hello limit=0 (exit 3)
