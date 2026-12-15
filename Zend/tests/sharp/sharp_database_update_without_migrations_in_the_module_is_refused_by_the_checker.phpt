--TEST--
sharp database update in an app whose module binds no Migrations exits 1 with the checker's missing-service error and leaves no file
--FILE--
<?php
require __DIR__ . '/sharp_run.inc';

$root = program_project('sharp-database-update-none', 'vendor', ['app/Module.sharp' => "namespace App;\n\nmodule\n{}\n"]);
sharp_install($root);

[$output, $status] = sharp($root, 'database update');
echo preg_replace('/^.*(error\[missing-service\][^\n]*).*$/s', '$1', $output), "\nexit $status\n";
echo is_file("$root/.sharp/database-update/SharpDatabaseUpdate.sharp") ? "left a file\n" : "left no file\n";

remove_install($root);
remove_project($root);
?>
--EXPECT--
error[missing-service]: `SharpDatabaseUpdate` needs a `Migrations`, and no module binds one: the container can't build `SharpDatabaseUpdate`.
exit 1
left no file
