--TEST--
A PHP# program maps console commands with Sharp.System.Commands: each command's options are read into a struct, a kebab-case option binds the camelCase parameter, a missing option takes its default, --help prints the commands and a command's options, and an unknown command, an unknown option and a value the struct can't read write their problem to standard error and exit 1
--FILE--
<?php
require __DIR__ . '/program.inc';

$demo = static fn (string $name) => file_get_contents(__DIR__ . "/Demo/$name.sharp");
$root = program_project('console-commands', 'vendor', [
    'composer.json' => '{"type": "project", "autoload": {"psr-4": {"Demo\\\\": "app/", "App\\\\Console\\\\": "app/Console/"}}}' . "\n",
    'mago.toml' => "[source]\npaths = [\"app\"]\nincludes = [\"vendor\"]\n",
    'app/OrdersCommands.sharp' => $demo('OrdersCommands'),
    'app/OrderPruner.sharp' => $demo('OrderPruner'),
    'app/PruneOptions.sharp' => $demo('PruneOptions'),
]);

// Runs the program with each command line as PHP runs a script, and prints what it wrote to stdout and stderr apart, and its status.
foreach ([
    'orders:prune --days 7 --dry-run',
    'orders:prune',
    'orders:prune --days=7',
    '--help',
    'orders:prune --help',
    'orders:purge',
    'orders:prune --days many',
    'orders:prune --weeks 2',
    '',
] as $arguments) {
    $php = escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' ' . getenv('TEST_PHP_EXTRA_ARGS');
    exec('cd ' . escapeshellarg($root) . " && $php app/OrdersCommands.sharp $arguments 2>stderr.txt", $output, $status);
    $errors = trim(file_get_contents("$root/stderr.txt"));
    echo "php OrdersCommands.sharp $arguments: exit $status\n";
    foreach ($output as $line) {
        echo "  stdout: $line\n";
    }
    foreach ($errors === '' ? [] : explode("\n", $errors) as $line) {
        echo "  stderr: $line\n";
    }
    $output = [];
}

remove_project($root);
?>
--EXPECT--
php OrdersCommands.sharp orders:prune --days 7 --dry-run: exit 0
  stdout: days=7 dryRun=true
php OrdersCommands.sharp orders:prune: exit 0
  stdout: days=30 dryRun=false
php OrdersCommands.sharp orders:prune --days=7: exit 0
  stdout: days=7 dryRun=false
php OrdersCommands.sharp --help: exit 0
  stdout: orders:prune  Deletes orders older than --days days.
php OrdersCommands.sharp orders:prune --help: exit 0
  stdout: Deletes orders older than --days days.
  stdout:   --days <int> (default: 30)
  stdout:   --dry-run <bool> (default: false)
php OrdersCommands.sharp orders:purge: exit 1
  stderr: Unrecognized command 'orders:purge'.
  stderr: orders:prune  Deletes orders older than --days days.
php OrdersCommands.sharp orders:prune --days many: exit 1
  stderr: days: expected int, got string 'many'
  stderr: Run 'orders:prune --help' for its options.
php OrdersCommands.sharp orders:prune --weeks 2: exit 1
  stderr: Unrecognized option '--weeks'.
  stderr: Run 'orders:prune --help' for its options.
php OrdersCommands.sharp : exit 1
  stderr: Required command was not provided.
  stderr: orders:prune  Deletes orders older than --days days.
