--TEST--
sharp run <file.sharp> runs a program of the project, whose environment holds the .env file's variables unless --no-build is given
--FILE--
<?php
require __DIR__ . '/sharp_run.inc';

$root = program_project('sharp-run-program', 'vendor', [
    'app/Commands.sharp' => GREETER,
    '.env' => "# the development environment\nGREETING=hi\n",
]);
sharp_install($root);

foreach (['run app/Commands.sharp hello', 'run', 'run --no-build app/Commands.sharp hello'] as $arguments) {
    [$output, $status] = sharp($root, $arguments);
    $line = array_values(array_filter(explode("\n", $output), fn ($line) => str_starts_with($line, 'greeting=')));
    echo "sharp $arguments: ", $line[0] ?? $output, " (exit $status)\n";
}

remove_install($root);
remove_project($root);
?>
--EXPECT--
sharp run app/Commands.sharp hello: greeting=hi argument=hello (exit 0)
sharp run: greeting=hi argument=none (exit 0)
sharp run --no-build app/Commands.sharp hello: greeting=nothing argument=hello (exit 0)
