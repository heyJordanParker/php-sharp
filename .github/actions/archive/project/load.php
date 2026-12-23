<?php

declare(strict_types=1);

// load.php <folder>: loads every class of the standard library that a project can name from the copy of the library in
// <folder>, and fails naming each class that doesn't load. A project names no class of Sharp\Analysis or Sharp\Internal.
$library = $argv[1];
require $library . '/autoload.php';
require __DIR__ . '/vendor/autoload.php';
if (SHARP_LIBRARY !== realpath($library)) {
    fwrite(STDERR, 'The library in ' . SHARP_LIBRARY . " loaded, not the one in {$library}.\n");
    exit(1);
}

$root = SHARP_LIBRARY . '/library/';
$loaded = 0;
$failed = [];
foreach (new RecursiveIteratorIterator(new RecursiveDirectoryIterator($root . 'Sharp', FilesystemIterator::SKIP_DOTS)) as $file) {
    $class = strtr(substr($file->getPathname(), strlen($root), -strlen('.sharp')), '/', '\\');
    if ($file->getExtension() !== 'sharp' || $file->getBasename('.sharp') === 'Module'
        || str_starts_with($class, 'Sharp\\Analysis\\') || str_starts_with($class, 'Sharp\\Internal\\')) {
        continue;
    }
    try {
        if (class_exists($class) || interface_exists($class, false) || trait_exists($class, false)) {
            $loaded++;
        } else {
            $failed[] = "{$class}: its file declares no class of that name.";
        }
    } catch (Throwable $error) {
        $failed[] = "{$class}: {$error->getMessage()}";
    }
}

echo "Loaded {$loaded} classes of {$library}, and ", count($failed), " failed.\n";
foreach ($failed as $failure) {
    echo "{$failure}\n";
}
exit($failed === [] && $loaded > 0 ? 0 : 1);
