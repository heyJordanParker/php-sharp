<?php

declare(strict_types=1);

/*
 * Writes one 500-file app three times, in PHP#, in Go and in TypeScript, for benchmark/turnaround/run.php to build and
 * test: 50 modules of 8 source files and 2 test files each, 400 tests in all. The three hold the same types, the same
 * methods and the same tests, and module n calls module n - 1, so an edit to a module has callers in every language.
 *
 * Usage: php benchmark/turnaround/app.php <folder> [<modules>]
 *
 * It writes <folder>/sharp, <folder>/go and <folder>/ts. The folder must not exist.
 */

[$script, $folder, $modules] = $argv + [null, null, '50'];
if ($folder === null || !ctype_digit($modules) || (int) $modules < 1) {
    fwrite(STDERR, "Usage: php {$script} <folder> [<modules>]\n");
    exit(2);
}
if (file_exists($folder)) {
    fwrite(STDERR, "{$folder} exists.\n");
    exit(1);
}
$last = (int) $modules - 1;

foreach (['sharp', 'go', 'ts'] as $language) {
    $templates = __DIR__ . "/{$language}";
    $files = new RecursiveIteratorIterator(new RecursiveDirectoryIterator($templates, FilesystemIterator::SKIP_DOTS));
    foreach ($files as $file) {
        $name = substr($file->getPathname(), strlen($templates) + 1, -strlen('.txt'));
        $text = file_get_contents($file->getPathname());
        if (!str_contains($name, 'Shop') && !str_contains($name, 'shop')) {
            write("{$folder}/{$language}/{$name}", str_replace('{last}', (string) $last, whole($text, $last)));
            continue;
        }
        for ($n = 0; $n <= $last; $n++) {
            write("{$folder}/{$language}/" . str_replace(['Shop', 'shop'], ["Shop{$n}", "shop{$n}"], $name), module($text, $n));
        }
    }
}

/** The text of a file the app has once, with each `{each}` line written for every module, `{n}` its number. */
function whole(string $text, int $last): string
{
    $lines = [];
    foreach (explode("\n", $text) as $line) {
        if (!str_starts_with($line, '{each}')) {
            $lines[] = $line;
            continue;
        }
        for ($n = 0; $n <= $last; $n++) {
            $lines[] = str_replace('{n}', (string) $n, substr($line, strlen('{each}')));
        }
    }

    return implode("\n", $lines);
}

/** The text of module `$n`: `{n}` is its number, `{before}` the one before it, and a `{first}` or `{later}` line is kept in the first module or in the others alone. */
function module(string $text, int $n): string
{
    $lines = [];
    foreach (explode("\n", $text) as $line) {
        if (str_contains($line, $n === 0 ? '{later}' : '{first}')) {
            continue;
        }
        $lines[] = str_replace(['{first}', '{later}', '{n}', '{before}'], ['', '', (string) $n, (string) ($n - 1)], $line);
    }

    return implode("\n", $lines);
}

function write(string $path, string $contents): void
{
    if (!is_dir(dirname($path)) && !mkdir(dirname($path), 0o777, true)) {
        throw new RuntimeException('Could not create ' . dirname($path) . '.');
    }
    if (file_put_contents($path, $contents) === false) {
        throw new RuntimeException("Could not write {$path}.");
    }
}
