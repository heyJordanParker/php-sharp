--TEST--
A built project runs on whichever PHP# install runs it: its .sharp folder names no path of the machine that built it, and the engine loads the standard library beside its own library-code, after the library the build read is gone
--FILE--
<?php
require __DIR__ . '/project.inc';

const GREETER = <<<'SHARP'
namespace Installed;

public class Greeter
{
    public static string greet(string name) => new InvalidOperationException(`hello, ${name}`).getMessage().capitalized();
}

SHARP;

$built = copy_library(sys_get_temp_dir() . '/sharp-test-installed-built-' . getmypid());
$root = compile_project('installed', ['Greeter.sharp' => GREETER]);
// Another install of PHP#: the standard library beside its library-code, as the archive lays out libexec/sharp.
$install = sys_get_temp_dir() . '/sharp-test-installed-install-' . getmypid();
remove_project($install);
mkdir($install);
$code = realpath(dirname(getenv('TEST_PHP_EXECUTABLE')) . '/library-code');
exec('cp -R ' . escapeshellarg($built) . ' ' . escapeshellarg("$install/library") . ' && cp -R ' . escapeshellarg($code)
    . ' ' . escapeshellarg("$install/library-code"), result_code: $status);
$status === 0 || throw new RuntimeException("The copy of the install to $install failed");
remove_project(dirname($built));
clearstatcache(true);

foreach (['autoload.php', 'classes.php'] as $file) {
    $script = file_get_contents("$root/.sharp/$file");
    echo $file, ': ', preg_match("~(?<!\\. )'/~", $script) ? 'names an absolute path' : 'names no absolute path', "\n";
}
$run = 'require ' . var_export("$root/.sharp/autoload.php", true) . '; echo Installed\Greeter::greet("world"), "\n";';
echo shell_exec(escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' -n -d ' . escapeshellarg("sharp.library_code=$install/library-code")
    . ' -r ' . escapeshellarg($run) . ' 2>&1');
remove_project($root);
remove_project($install);
?>
--EXPECT--
autoload.php: names no absolute path
classes.php: names no absolute path
Hello, world
