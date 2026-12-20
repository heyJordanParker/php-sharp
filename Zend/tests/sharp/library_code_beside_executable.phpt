--TEST--
The engine loads the standard library's code from library-code beside its own executable, wherever the install is, and names the folder it read when it holds none
--FILE--
<?php
require __DIR__ . '/project.inc';

$library = dirname(PHP_BINARY) . '/library-code';
$install = sys_get_temp_dir() . '/sharp-install-' . getmypid();
mkdir("$install/bin", 0777, true);
copy(PHP_BINARY, "$install/bin/php");
chmod("$install/bin/php", 0755);
symlink(dirname(PHP_BINARY) . '/library', "$install/bin/library");

$script = 'require ' . var_export(__DIR__ . '/vendor/autoload.php', true) . ';'
    . '$basket = new Prebuilt\Basket(); Sharp\\Internal\\drive($basket->sell("tea", 2)); echo $basket->counted(), "\n";';
$run = fn () => shell_exec(escapeshellarg("$install/bin/php") . ' -n -r ' . escapeshellarg($script) . ' 2>&1');

// The install moved, with its code beside it.
mkdir("$install/bin/library-code");
foreach (glob("$library/*", GLOB_ONLYDIR) as $build) {
    mkdir("$install/bin/library-code/" . basename($build));
    foreach (glob("$build/*") as $file) {
        copy($file, "$install/bin/library-code/" . basename($build) . '/' . basename($file));
    }
}
echo trim($run()), "\n";

// The code removed.
foreach (glob("$install/bin/library-code/*/*") as $file) {
    unlink($file);
}
foreach (glob("$install/bin/library-code/*") as $folder) {
    rmdir($folder);
}
rmdir("$install/bin/library-code");
$output = $run();
echo str_contains($output, "The standard library's code is missing")
    && str_contains($output, realpath("$install/bin") . '/library-code') ? "The missing folder is named.\n" : "No folder named: $output\n";

unlink("$install/bin/library");
unlink("$install/bin/php");
rmdir("$install/bin");
rmdir($install);
?>
--EXPECT--
{"tea":2}
The missing folder is named.
