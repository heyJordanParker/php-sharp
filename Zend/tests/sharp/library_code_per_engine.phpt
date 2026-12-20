--TEST--
The standard library's code loads on the engine build it was written for, and the same code is refused as compiled for a different PHP# engine when its first bytes name another build
--FILE--
<?php
require __DIR__ . '/project.inc';

$folder = dirname(PHP_BINARY) . '/library-code';
$builds = glob("$folder/*", GLOB_ONLYDIR);
echo count($builds), " build of the engine has library code.\n";

$install = sys_get_temp_dir() . '/sharp-library-code-' . getmypid();
$other = "$install/library-code";
mkdir($install);
symlink(dirname(PHP_BINARY) . '/library', "$install/library");
$build = basename($builds[0]);
mkdir("$other/$build", 0777, true);
foreach (glob("$builds[0]/*") as $file) {
    $code = file_get_contents($file);
    $code[0] = chr(ord($code[0]) ^ 0xff);
    file_put_contents("$other/$build/" . basename($file), $code);
}

$script = 'require ' . var_export(__DIR__ . '/vendor/autoload.php', true) . ';'
    . '$basket = new Prebuilt\Basket(); Sharp\\Internal\\drive($basket->sell("tea", 2)); echo $basket->counted(), "\n";';
$run = fn (string $library) => shell_exec(
    escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' -n -d sharp.library_code=' . escapeshellarg($library)
    . ' -r ' . escapeshellarg($script) . ' 2>&1'
);

echo trim($run($folder)), "\n";
echo str_contains($run($other), 'was compiled for a different PHP# engine') ? "Another build's code is refused.\n" : "Another build's code ran.\n";

foreach (glob("$other/$build/*") as $file) {
    unlink($file);
}
rmdir("$other/$build");
rmdir($other);
unlink("$install/library");
rmdir($install);
?>
--EXPECT--
1 build of the engine has library code.
{"tea":2}
Another build's code is refused.
