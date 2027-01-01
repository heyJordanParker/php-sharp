<?php
// Runs the main of the project that `sharp build` compiled in the folder argv[1] on PHP#'s engine, with the other
// arguments as the program's own. sharp/bin/fuzz-native asks it which side is right where the native program differs.

declare(strict_types=1);

$project = $argv[1];
$argv = ['program', ...array_slice($argv, 2)];
$argc = count($argv);
$_SERVER['argv'] = $argv;
$_SERVER['argc'] = $argc;
require "$project/.sharp/autoload.php";

function made(string $type): object
{
    $type = ['Sharp\IO\Console' => 'Sharp\IO\SystemConsole', 'Sharp\System\Environment' => 'Sharp\System\SystemEnvironment'][$type] ?? $type;
    $class = new ReflectionClass($type);
    $arguments = array_map(static fn (ReflectionParameter $one): object => made((string) $one->getType()), $class->getConstructor()?->getParameters() ?? []);

    return $class->newInstanceArgs($arguments);
}

(new ReflectionMethod('App\Commands', 'main'))->invoke(made('App\Commands'));
