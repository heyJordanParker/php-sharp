--TEST--
sharp run <file.sharp> outside any project builds the file as an implicit project, runs it with its arguments, builds nothing the second time, and refuses a file with no namespace or no main
--FILE--
<?php
require __DIR__ . '/sharp_run.inc';

$root = sys_get_temp_dir() . '/sharp-run-lone-' . getmypid();
mkdir($root);
sharp_install($root);
putenv("XDG_CACHE_HOME=$root/cache");

file_put_contents("$root/Hi.sharp", "#!/usr/bin/env -S sharp run\n" . str_replace("Commands", "Hi", GREETER));
file_put_contents("$root/NoNamespace.sharp", "public class Hi\n{\n    public void main() {}\n}\n");
file_put_contents("$root/NoMain.sharp", "namespace App;\n\npublic class Hi\n{}\n");

foreach (['run Hi.sharp a b', 'run Hi.sharp a b', 'run NoNamespace.sharp', 'run NoMain.sharp'] as $arguments) {
    [$output, $status] = sharp($root, $arguments);
    $line = array_values(array_filter(explode("\n", $output), fn ($line) => str_starts_with($line, 'greeting=') || str_starts_with($line, 'error:')));
    echo "sharp $arguments: ", $line[0] ?? $output, " (exit $status)\n";
}
echo count(glob("$root/cache/mago/run/*")), " project folder\n";

remove_install($root);
remove_project($root);
?>
--EXPECT--
sharp run Hi.sharp a b: greeting=nothing argument=a (exit 0)
sharp run Hi.sharp a b: greeting=nothing argument=a (exit 0)
sharp run NoNamespace.sharp: error: NoNamespace.sharp declares no namespace. Write `namespace App;` as its first line. (exit 1)
sharp run NoMain.sharp: error: NoMain.sharp has no class with a `main` method. Write one: `public ExitCode main()` in the program's class. (exit 1)
1 project folder
