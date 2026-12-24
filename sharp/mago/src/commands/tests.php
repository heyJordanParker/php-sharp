<?php

$root = dirname(__DIR__);
require __DIR__ . '/autoload.php';

const TEST = 'Sharp\Testing\Test';

function test_classes(string $root): array
{
    // The command that starts the runner hands it the project's test folders, as a list of prefix and folder pairs.
    $pairs = json_decode(getenv('SHARP_TEST_FOLDERS') ?: '[]', true);
    $classes = [];
    foreach ($pairs as [$prefix, $folders]) {
        foreach ((array) $folders as $folder) {
            $base = "$root/" . rtrim($folder, '/');
            if (!is_dir($base)) {
                continue;
            }
            $files = new RecursiveIteratorIterator(new RecursiveDirectoryIterator($base, FilesystemIterator::SKIP_DOTS));
            foreach ($files as $file) {
                if ($file->getExtension() === 'sharp') {
                    $relative = substr($file->getPathname(), strlen($base) + 1, -strlen('.sharp'));
                    $names = [$prefix . str_replace('/', '\\', $relative)];
                    if (preg_match('/^namespace\s+([\w.]+)\s*;/m', file_get_contents($file->getPathname()), $namespace) === 1) {
                        $names[] = str_replace('.', '\\', $namespace[1]) . '\\' . basename($relative);
                    }
                    $classes[$names[0]] = $names;
                }
            }
        }
    }
    ksort($classes);

    return array_values($classes);
}

function test_cases(string $root, string $filter): array
{
    $cases = [];
    // The command that starts the runner names, in a file, the tests no edit since they passed can reach, and the
    // classes that hold no other.
    $leftOut = json_decode(file_get_contents(getenv('SHARP_TEST_SKIPPED')), true);
    $skipped = array_flip($leftOut['tests']);
    $unloaded = array_flip($leftOut['classes']);
    foreach (test_classes($root) as $names) {
        // Loading a class costs far more than finding it, so a run of few tests loads few.
        if (array_any($names, fn (string $name): bool => isset($unloaded[$name]))) {
            continue;
        }
        $reflection = null;
        foreach ($names as $name) {
            try {
                if (class_exists($name)) {
                    $reflection = new ReflectionClass($name);
                    break;
                }
            } catch (Throwable) {
            }
        }
        if ($reflection === null) {
            continue;
        }
        $class = $reflection->getName();
        foreach ($reflection->getMethods(ReflectionMethod::IS_PUBLIC) as $method) {
            $attributes = $method->getAttributes(TEST);
            $test = "$class::{$method->getName()}";
            if ($attributes === [] || isset($skipped[$test]) || ($filter !== '' && !str_contains($test, $filter))) {
                continue;
            }
            $given = $attributes[0]->getArguments();
            $arguments = $given['arguments'] ?? $given[0] ?? null;
            foreach ($arguments === null ? [[]] : array_map(fn ($argument) => [$argument], $arguments) as $values) {
                $label = $method->getName() . '(' . implode(', ', array_map(fn ($value) => json_encode($value), $values)) . ')';
                $cases[] = [$class, $method, $values, $label, $test];
            }
        }
    }

    return $cases;
}

$mode = $_SERVER['argv'][1] ?? '';
if ($mode === 'list') {
    foreach (test_cases($root, $_SERVER['argv'][2] ?? '') as [, , , $label, $test]) {
        echo $test, "\t", $label, "\n";
    }
    exit(0);
}

if ($mode === 'run') {
    $share = (int) $_SERVER['argv'][2];
    $of = (int) $_SERVER['argv'][3];
    foreach (test_cases($root, $_SERVER['argv'][4] ?? '') as $at => [$class, $method, $values, $label]) {
        if ($at % $of !== $share) {
            continue;
        }
        $failure = null;
        try {
            $object = new $class();
            $filled = method_exists($object, '__sharpStartTest');
            if ($filled) {
                $object->__sharpStartTest();
            }
            try {
                $method->invokeArgs($object, $values);
            } finally {
                if ($filled) {
                    $object->__sharpEndTest();
                }
            }
        } catch (Throwable $thrown) {
            $expected = $thrown instanceof Sharp\Testing\ExpectationFailed;
            $frame = $expected ? (array_values(array_filter($thrown->getTrace(), fn ($step) => isset($step['file'])))[0] ?? []) : [];
            $failure = ($frame['file'] ?? $thrown->getFile()) . ':' . ($frame['line'] ?? $thrown->getLine()) . ': '
                . ($expected ? $thrown->getMessage() : $thrown::class . ': ' . $thrown->getMessage());
        }
        echo json_encode(['at' => $at, 'label' => $label, 'failure' => $failure]), "\n";
    }
    exit(0);
}

fwrite(fopen('php://stderr', 'w'), "usage: tests.php list [filter] | run <share> <of> [filter]\n");
exit(2);
