<?php

require __DIR__ . '/project.inc';

// The program spec section 27 shows, which a project holds as app/Console/Import.sharp.
const IMPORT = <<<'SHARP'
#!/usr/bin/env php
namespace App.Console;

import Sharp.System.Environment;
import Sharp.System.ExitCode;

public class Import
{
    private Environment environment;

    public Import(Environment environment)
    {
        this.environment = environment;
    }

    public ExitCode main()
    {
        if (this.environment.arguments().count() < 2) {
            return new ExitCode(64);
        }

        return ExitCode.success;
    }
}

SHARP;

// An application whose Composer vendor folder is $vendor, composer.json's config.vendor-dir unless it is `vendor`, with
// the PHP# package installed in it, Composer's loader serving App\ from app/ and Sharp\ from the package's library, and
// Import.sharp, each file of $files written over the file of its path. Returns the project's folder, compiled.
function program_project(string $name, string $vendor, array $files = []): string
{
    $config = $vendor === 'vendor' ? '' : ', "config": {"vendor-dir": "' . $vendor . '"}';

    return compile_project($name, array_replace(install_library($vendor) + [
        'composer.json' => '{"type": "project", "autoload": {"psr-4": {"App\\\\": "app/"}}' . $config . "}\n",
        'mago.toml' => "[source]\npaths = [\"app\"]\nincludes = [\"$vendor\"]\n",
        'app/Console/Import.sharp' => IMPORT,
    ], $files));
}

// Runs $command in the project at $root with the PHP of the test, and prints what it wrote and its exit status.
function run_program(string $root, string $command): void
{
    $php = escapeshellarg(getenv('TEST_PHP_EXECUTABLE')) . ' ' . getenv('TEST_PHP_EXTRA_ARGS');
    exec('cd ' . escapeshellarg($root) . " && $php $command 2>&1", $output, $status);
    echo "php $command\n";
    foreach ($output as $line) {
        echo "  $line\n";
    }
    echo "exit $status\n";
}
