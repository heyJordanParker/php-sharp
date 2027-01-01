<?php

// Runs the same Suite.php on the PHP engine: `php engine.php <package folder> <Suite.php>`, from the package folder.

require __DIR__ . '/TestCase.php';
[, $package, $suite] = $argv;
require $package . '/vendor/autoload.php';
require dirname($suite) . '/Mocks.php';
foreach (new RecursiveIteratorIterator(new RecursiveDirectoryIterator($package . '/tests')) as $file) {
    if (str_ends_with($file->getFilename(), 'Test.php')) {
        require_once $file->getPathname();
    }
}
require $suite;
\Harness\Suite::run();
