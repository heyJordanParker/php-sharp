<?php

$root = dirname(__DIR__);
require __DIR__ . '/autoload.php';

const TEST = 'Sharp\Testing\Test';

function test_classes(string $root): array
{
    $composer = json_decode(file_get_contents("$root/composer.json"), true);
    $classes = [];
    foreach ($composer['autoload-dev']['psr-4'] ?? [] as $prefix => $folders) {
        foreach ((array) $folders as $folder) {
            $base = "$root/" . rtrim($folder, '/');
            if (!is_dir($base)) {
                continue;
            }
            $files = new RecursiveIteratorIterator(new RecursiveDirectoryIterator($base, FilesystemIterator::SKIP_DOTS));
            foreach ($files as $file) {
                if ($file->getExtension() === 'sharp') {
                    $relative = substr($file->getPathname(), strlen($base) + 1, -strlen('.sharp'));
                    $classes[] = $prefix . str_replace('/', '\\', $relative);
                }
            }
        }
    }
    sort($classes);

    return $classes;
}

function test_cases(ReflectionMethod $method): ?array
{
    $attributes = $method->getAttributes(TEST);
    if ($attributes === []) {
        return null;
    }
    $given = $attributes[0]->getArguments();
    $arguments = $given['arguments'] ?? $given[0] ?? null;

    return $arguments === null ? [[]] : array_map(fn ($argument) => [$argument], $arguments);
}

function test_label(string $name, array $arguments): string
{
    return $name . '(' . implode(', ', array_map(fn ($argument) => json_encode($argument), $arguments)) . ')';
}

$mode = $_SERVER['argv'][1] ?? '';
if ($mode === 'list') {
    $filter = $_SERVER['argv'][2] ?? '';
    foreach (test_classes($root) as $class) {
        try {
            if (!class_exists($class)) {
                continue;
            }
            $reflection = new ReflectionClass($class);
        } catch (Throwable) {
            continue;
        }
        foreach ($reflection->getMethods(ReflectionMethod::IS_PUBLIC) as $method) {
            $cases = test_cases($method);
            foreach ($cases ?? [] as $index => $arguments) {
                if ($filter !== '' && !str_contains("$class::{$method->getName()}", $filter)) {
                    continue;
                }
                echo implode("\t", [$class, $method->getName(), $index, test_label($method->getName(), $arguments)]), "\n";
            }
        }
    }
    exit(0);
}

if ($mode === 'run') {
    [, , $class, $name, $index] = $_SERVER['argv'];
    $method = new ReflectionMethod($class, $name);
    $arguments = test_cases($method)[(int) $index];
    try {
        $method->invokeArgs(new $class(), $arguments);
    } catch (Throwable $failure) {
        $frame = $failure instanceof Sharp\Testing\ExpectationFailed ? ($failure->getTrace()[0] ?? []) : [];
        $file = $frame['file'] ?? $failure->getFile();
        $line = $frame['line'] ?? $failure->getLine();
        echo "$file:$line: ", $failure instanceof Sharp\Testing\ExpectationFailed ? $failure->getMessage() : $failure::class . ': ' . $failure->getMessage(), "\n";
        exit(1);
    }
    exit(0);
}

fwrite(fopen('php://stderr', 'w'), "usage: tests.php list [filter] | run <class> <method> <case>\n");
exit(2);
