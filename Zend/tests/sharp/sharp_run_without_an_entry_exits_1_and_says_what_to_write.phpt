--TEST--
sharp run in a project with neither app/Web.sharp nor app/Commands.sharp exits 1 and says what to write
--FILE--
<?php
require __DIR__ . '/sharp_run.inc';

$root = program_project('sharp-run-empty', 'vendor');
sharp_install($root);

[$output, $status] = sharp($root, 'run');
echo $output, "\nexit $status\n";

remove_install($root);
remove_project($root);
?>
--EXPECT--
error: this project has no app/Web.sharp or app/Commands.sharp to run. Write one, or run a program: sharp run <file.sharp>
exit 1
