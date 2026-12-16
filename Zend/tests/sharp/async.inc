<?php

require_once __DIR__ . '/program.inc';

// The project of one app/Page.sharp holding $source, written and not compiled, so a test reads the compile's errors
// and then the file `mago analyze --fix` leaves.
function async_project(string $name, string $source, array $more = []): string
{
    $root = sys_get_temp_dir() . "/sharp-test-$name-" . getmypid();
    remove_project($root);
    mkdir($root);
    $root = realpath($root);
    $files = install_library('vendor') + [
        'composer.json' => '{"type": "project", "autoload": {"psr-4": {"App\\\\": "app/"}}}' . "\n",
        'mago.toml' => "[source]\npaths = [\"app\"]\nincludes = [\"vendor\"]\n",
        'app/Page.sharp' => $source,
    ] + $more;
    foreach ($files as $path => $contents) {
        is_dir(dirname("$root/$path")) || mkdir(dirname("$root/$path"), recursive: true);
        file_put_contents("$root/$path", $contents);
    }

    return $root;
}

// Each error line of `mago compile` in the project at $root, without its position.
function async_errors(string $root): array
{
    exec(escapeshellarg(getenv('TEST_MAGO_EXECUTABLE')) . ' --no-version-check --workspace ' . escapeshellarg($root) . ' compile 2>&1', $output);
    $lines = [];
    foreach ($output as $line) {
        if (preg_match('/^\S+?:(\d+):\d+:error - ([a-z-]+): (.*)$/', $line, $match) === 1 && !in_array($match[2], ['unused-class', 'too-wide-member'], true)) {
            $lines[] = $match[3];
        }
    }

    return $lines;
}

// Applies every fix `mago analyze --fix` has in the project at $root, and returns its app/Page.sharp.
function async_fix(string $root): string
{
    exec(escapeshellarg(getenv('TEST_MAGO_EXECUTABLE')) . ' --no-version-check --workspace ' . escapeshellarg($root) . ' analyze --fix 2>&1');

    return file_get_contents("$root/app/Page.sharp");
}

// Applies every fix `mago fix` has in the project at $root, which analyzes again after each pass until no fix applies,
// and returns its app/Page.sharp.
function async_fix_stable(string $root): string
{
    exec(escapeshellarg(getenv('TEST_MAGO_EXECUTABLE')) . ' --no-version-check --workspace ' . escapeshellarg($root) . ' fix --no-guard --no-lint --no-fmt 2>&1');

    return file_get_contents("$root/app/Page.sharp");
}
